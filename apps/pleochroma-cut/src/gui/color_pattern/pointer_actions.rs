//! What the stage's pointer and a new size of the window do: picking and dragging the handles
//! of the slice, and drawing the stage again for its new size.

use super::{
    actions::{act, ensure_solved, refresh_all},
    preview, rename,
    session::{Drag, Host, with_session},
    view,
};
use crate::ColorPatternModel;
use pleochroma_editor::color_pattern::{
    cross_section::{dragged_value, pick_handle},
    model::f64_of,
    order::stored_to_row,
    session::{PatternAction, VIEW_SLICE},
};
use slint::ComponentHandle;

/// The pointer over the Slice: `kind` 0 down, 1 move, 2 up, 3 cancel.
pub(super) fn pointer(host: &Host, fx: f32, fy: f32, kind: i32) {
    if kind == POINTER_CANCEL {
        // A canceled gesture ends like a release, wherever the view is now, so a later
        // move without a new press cannot edit the layer.
        pointer_up(host);
        with_session(host, |session| session.hover = None);
        with_session(host, |session| preview::push_handles(&host.window, session));
        return;
    }
    if with_session(host, |session| session.core.view() != VIEW_SLICE).unwrap_or(true) {
        return;
    }
    let (fx, fy) = (f64_of(fx), f64_of(fy));
    match kind {
        0 => pointer_down(host, fx, fy),
        1 => pointer_move(host, fx, fy),
        _ => pointer_up(host),
    }
}

/// `kind` of a canceled pointer gesture (`viewport_pointer`).
const POINTER_CANCEL: i32 = 3;

/// A press: picks the handle under the pointer and starts dragging it; a press that misses every
/// handle selects the zone under it.
fn pointer_down(host: &Host, fx: f64, fy: f64) {
    rename::settle_typed(host);
    let zone = with_session(host, |session| {
        let view = preview::area_view(&host.window, session.stone_width_mm);
        if let Some(index) = pick_handle(&session.handles, view, fx, fy) {
            let handle = session.handles[index];
            let layer = session.core.layer_at(handle.zone)?;
            session.drag = Some(Drag { layer, handle });
            session.hover = Some(index);
            preview::push_handles(&host.window, session);
            return None;
        }
        preview::zone_under(session, view, fx, fy)
    })
    .flatten();
    let Some(zone) = zone else {
        return;
    };
    let row = with_session(host, |session| {
        (session.core.selected() != zone)
            .then(|| stored_to_row(zone, session.core.pattern().zones.len()))
    })
    .flatten();
    if let Some(row) = row {
        act(host, PatternAction::SelectRow(row));
    }
}

/// What a pointer move did.
enum Moved {
    /// A handle was dragged and the pattern changed.
    Dragged,
    /// The handle under the pointer changed.
    Hovered,
}

/// A move: drags the handle (one undo step for the whole drag) or updates the hover.
fn pointer_move(host: &Host, fx: f64, fy: f64) {
    let now_ms = host.now_ms();
    let moved = with_session(host, |session| {
        let view = preview::area_view(&host.window, session.stone_width_mm);
        let Some(drag) = session.drag else {
            let hover = pick_handle(&session.handles, view, fx, fy);
            if hover == session.hover {
                return None;
            }
            session.hover = hover;
            return Some(Moved::Hovered);
        };
        let (x_mm, z_mm) = view.at_fraction(fx, fy);
        // The layer keeps its number; its stored index may be another one now.
        let stored = session.core.index_of_layer(drag.layer)?;
        let pattern = session.core.pattern();
        let zone = pattern.zone(stored)?;
        let value = dragged_value(
            &drag.handle,
            zone,
            x_mm,
            z_mm,
            pattern.relative_to_stone,
            session.stone_width_mm,
        )?;
        let action = PatternAction::DragHandle {
            zone: stored,
            parameter: drag.handle.parameter,
            value,
        };
        if !session.apply(action, now_ms).changed {
            return None;
        }
        session.undrawn_drag = true;
        Some(Moved::Dragged)
    })
    .flatten();
    match moved {
        Some(Moved::Dragged) => {
            with_session(host, |session| {
                view::present_drag(&host.window, session);
                preview::redraw_slice(host, session);
            });
        }
        Some(Moved::Hovered) => {
            with_session(host, |session| {
                preview::push_handles(&host.window, session);
            });
        }
        None => {}
    }
}

/// A release: ends the drag; the Current Design preview catches up.
fn pointer_up(host: &Host) {
    let now_ms = host.now_ms();
    let undrawn = with_session(host, |session| {
        // Ends the drag too.
        let _ = session.apply(PatternAction::DragEnd, now_ms);
        std::mem::take(&mut session.undrawn_drag)
    })
    .unwrap_or(false);
    if undrawn {
        ensure_solved(host);
        refresh_all(host);
    }
    // A size that changed during the drag is caught up with.
    stage_resized(host);
}

/// Whether a size differs by more than 2 px in one direction.
fn moved(old: (f32, f32), new: (f32, f32)) -> bool {
    (old.0 - new.0).abs() > 2.0 || (old.1 - new.1).abs() > 2.0
}

/// The window or its picture area has a new size: the `narrow` flag follows it, and the
/// pictures are drawn again for a picture area or inset that changed (no drag running).
pub(super) fn stage_resized(host: &Host) {
    let model = host.window.global::<ColorPatternModel>();
    let narrow = view::window_narrow(&host.window);
    if model.get_narrow() != narrow {
        model.set_narrow(narrow);
    }
    let area = preview::area_of(&host.window);
    let inset = preview::inset_area_of(&host.window);
    let resized = with_session(host, |session| {
        session.drag.is_none()
            && (moved(session.drawn_area, area) || moved(session.drawn_inset, inset))
    })
    .unwrap_or(false);
    if resized {
        preview::refresh(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::color_pattern::test_host;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::LogicalSize;

    #[test]
    fn a_size_counts_as_new_above_two_pixels() {
        let base = (100.0, 100.0);
        assert!(!moved(base, (102.0, 100.0)));
        assert!(moved(base, (102.1, 100.0)));
        assert!(moved(base, (100.0, 97.9)));
        assert!(!moved(base, base));
    }

    #[test]
    fn a_new_size_is_told_and_the_stage_redraws() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let m = t.model();
            m.set_preview_area_width(400.0);
            m.set_preview_area_height(300.0);
            m.set_inset_area_width(210.0);
            m.set_inset_area_height(180.0);
            m.invoke_stage_resized();
            let ticket = || t.host.preview.current();

            m.set_preview_area_width(500.0);
            m.invoke_stage_resized();
            assert_eq!(t.read(|s| s.drawn_area), (500.0, 300.0));
            m.set_inset_area_width(170.0);
            m.invoke_stage_resized();
            assert_eq!(t.read(|s| s.drawn_inset), (170.0, 180.0));
            let before = ticket();
            m.invoke_stage_resized();
            assert_eq!(ticket(), before);

            m.invoke_select_layer(t.layer_id(0));
            let (x, y) = t
                .read(|s| {
                    let view = preview::area_view(&t.host.window, s.stone_width_mm);
                    s.handles.first().map(|handle| {
                        pleochroma_editor::color_pattern::cross_section::handle_fractions(
                            handle, view,
                        )
                    })
                })
                .expect("a handle of the selected layer");
            m.invoke_viewport_pointer(x, y, 0);
            assert!(t.read(|s| s.drag.is_some()));
            m.set_preview_area_width(600.0);
            m.invoke_stage_resized();
            assert_eq!(t.read(|s| s.drawn_area), (500.0, 300.0));
            m.invoke_viewport_pointer(x, y, 2);
            assert_eq!(t.read(|s| s.drawn_area), (600.0, 300.0));

            t.host.window.window().set_size(LogicalSize::new(1059.0, 700.0));
            m.invoke_stage_resized();
            assert!(m.get_narrow());
            t.host.window.window().set_size(LogicalSize::new(1060.0, 700.0));
            m.invoke_stage_resized();
            assert!(!m.get_narrow());

            m.invoke_cancel();
            m.invoke_stage_resized();
        });
    }
}
