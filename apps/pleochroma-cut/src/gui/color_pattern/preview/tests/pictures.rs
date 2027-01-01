//! What the stage holds: no picture of an earlier design or session.

use super::{block_brilliant, refresh, test_host};
use crate::{
    bridge::pixel_buffer::rgba_image,
    gui::{color_pattern::session::with_session, editor::StoneOnView},
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::{Image, Model, SharedPixelBuffer};

/// A picture of `width` by `height` pixels.
fn picture(width: u32, height: u32) -> Image {
    rgba_image(SharedPixelBuffer::new(width, height))
}

/// The window on a session that has a design.
fn open_on_a_design() -> test_host::TestHost {
    let t = test_host::open(test_host::solved_session());
    with_session(&t.host, |session| {
        session.take_design(StoneOnView::Library(1), Some(block_brilliant()));
    });
    t
}

#[test]
fn a_closed_pattern_window_keeps_no_picture() {
    on_ui_thread(|| {
        let t = open_on_a_design();
        with_session(&t.host, |session| {
            session.design_image = Some(SharedPixelBuffer::new(4, 3));
        });
        refresh(&t.host);
        let m = t.model();
        assert_eq!(m.get_preview_image().size().width, 4);
        m.set_inset_image(picture(5, 5));
        m.set_render_notice("x".into());
        m.invoke_cancel();
        assert_eq!(m.get_preview_image().size().width, 0);
        assert_eq!(m.get_inset_image().size().width, 0);
        assert_eq!(m.get_render_state(), 0);
        assert_eq!(m.get_render_notice(), "");
        assert_eq!(m.get_handle_points().row_count(), 0);
        assert!(with_session(&t.host, |_| ()).is_none());
    });
}

#[test]
fn a_redraw_never_keeps_an_older_picture() {
    on_ui_thread(|| {
        let t = open_on_a_design();
        let m = t.model();
        let stale = || {
            m.set_preview_image(picture(5, 5));
            m.set_inset_image(picture(5, 5));
        };
        stale();
        refresh(&t.host);
        assert_eq!(m.get_preview_image().size().width, 0);

        m.invoke_view_changed(1);
        stale();
        refresh(&t.host);
        assert_eq!(m.get_inset_image().size().width, 0);

        with_session(&t.host, |session| {
            session.design_image = Some(SharedPixelBuffer::new(4, 3));
        });
        refresh(&t.host);
        assert_eq!(m.get_inset_image().size().width, 4);
    });
}

#[test]
fn a_failed_first_render_leaves_an_empty_stage_with_its_reason() {
    on_ui_thread(|| {
        let t = open_on_a_design();
        let m = t.model();
        // The window's first layout reports its size, which redraws the stage.
        pump(300);
        m.set_preview_image(picture(5, 5));
        refresh(&t.host);
        pump(300);
        assert_eq!(m.get_preview_image().size().width, 0);
        assert_eq!(m.get_render_state(), 0);
        assert!(
            m.get_render_notice()
                .starts_with("The preview could not be drawn")
        );
    });
}
