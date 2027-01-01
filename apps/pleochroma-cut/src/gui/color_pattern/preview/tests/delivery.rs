//! What a finished Stone render does to the session and to the window.

use super::{
    Frame, Session, StageFailures, StageStatus, block_brilliant, deliver,
    solved_watermelon, take_rendered, test_host,
};
use crate::gui::{
    color_pattern::{actions, session::with_session, stage_painter::PaintTarget},
    editor::StoneOnView,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::material::pattern::OwnColor;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::color_pattern::{
    session::{PatternAction, VIEW_CRYSTAL, VIEW_SLICE, VIEW_STONE},
    text,
};
use slint::SharedPixelBuffer;

/// A 4 by 3 frame.
fn frame(done: bool, note: Option<&str>) -> Frame {
    Frame {
        image: SharedPixelBuffer::new(4, 3),
        done,
        note: note.map(str::to_owned),
    }
}

/// Where the pixels of the session's picture are, `None` without one.
fn picture_at(session: &Session) -> Option<*const u8> {
    session
        .design_image
        .as_ref()
        .map(|image| image.as_bytes().as_ptr())
}

#[test]
fn a_failed_stone_render_is_readable_until_the_next_frame() {
    let mut session = Session::blank(
        solved_watermelon(),
        GemMaterial::diamond(),
        OwnColor::single([50.0, 30.0, 100.0]),
    );
    session.take_design(StoneOnView::Library(1), Some(block_brilliant()));
    let main = Some(PaintTarget::Main);
    let inset = Some(PaintTarget::Inset);
    let rows = [
        (VIEW_STONE, Err("x".into()), 0, "x", None),
        (VIEW_STONE, Ok(frame(false, None)), 1, "", main),
        (
            VIEW_STONE,
            Ok(frame(true, Some("Light was lost."))),
            0,
            "Light was lost.",
            main,
        ),
        (VIEW_SLICE, Err("y".into()), 0, "", None),
        (VIEW_SLICE, Ok(frame(true, None)), 0, "", inset),
        (VIEW_CRYSTAL, Ok(frame(true, None)), 0, "", None),
        (VIEW_CRYSTAL, Ok(frame(false, None)), 0, "", None),
    ];
    for (row, (view, result, render_state, notice, place)) in rows.into_iter().enumerate() {
        session.apply(PatternAction::ViewChanged(view), 0.0);
        let before = picture_at(&session);
        let failed = result.is_err();
        let status = take_rendered(&mut session, result);
        assert!(status.hint.ends_with(text::PREVIEW_NOTE), "row {row}");
        let expected = StageStatus {
            render_state,
            notice: notice.to_owned(),
            hint: status.hint.clone(),
            place,
        };
        assert_eq!(status, expected, "row {row}");
        if failed {
            assert_eq!(picture_at(&session), before, "row {row}");
        } else {
            assert!(session.design_image.is_some(), "row {row}");
        }
    }
}

#[test]
fn a_frame_of_an_older_ticket_is_not_shown() {
    on_ui_thread(|| {
        let t = test_host::open(test_host::solved_session());
        let m = t.model();
        with_session(&t.host, |session| {
            session.take_design(StoneOnView::Library(1), Some(block_brilliant()));
        });
        actions::refresh_all(&t.host);
        m.invoke_view_changed(VIEW_STONE);
        // The workers of this window refuse every thread; their sentences are not the subject.
        with_session(&t.host, |session| {
            session.failures = StageFailures::default();
        });

        let old = t.host.preview.next_ticket();
        let now = t.host.preview.next_ticket();
        deliver(&t.host, old, Ok(frame(true, None)));
        assert_eq!(m.get_preview_image().size().width, 0);
        deliver(&t.host, now, Ok(frame(true, None)));
        let size = m.get_preview_image().size();
        assert_eq!((size.width, size.height), (4, 3));
        deliver(&t.host, 0, Err("An old one.".into()));
        assert_eq!(m.get_render_notice(), "");
        deliver(&t.host, now, Err("The preview could not be drawn.".into()));
        assert_eq!(m.get_render_notice(), "The preview could not be drawn.");

        m.invoke_cancel();
        assert!(t.host.session.borrow().is_none());
        deliver(&t.host, t.host.preview.current(), Ok(frame(true, None)));
        assert_eq!(m.get_preview_image().size().width, 0);
    });
}
