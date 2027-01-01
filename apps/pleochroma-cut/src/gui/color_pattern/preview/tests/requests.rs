//! What the stage asks of its workers, when, and what it does with a refusal.

use super::{
    Source, StageFailures, block_brilliant, deliver_outline, deliver_picture, outline_key,
    refresh, sources, stage_text, test_host,
};
use crate::gui::{
    color_pattern::{actions, session::with_session, stage_painter::PaintTarget},
    editor::StoneOnView,
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::color_pattern::stage_messages::StageMessages;
use slint::{Rgba8Pixel, SharedPixelBuffer};

/// The window on a session with a design on view, the first Stone render already asked for.
fn on_a_design() -> test_host::TestHost {
    let t = test_host::open(test_host::solved_session());
    with_session(&t.host, |session| {
        session.take_design(StoneOnView::Library(1), Some(block_brilliant()));
    });
    actions::refresh_all(&t.host);
    pump(300);
    t
}

#[test]
fn every_view_says_where_both_pictures_come_from() {
    let rows = [
        (0, true, (Source::Render, Source::Slice)),
        (0, false, (Source::Slice, Source::Rod)),
        (1, true, (Source::Slice, Source::Render)),
        (1, false, (Source::Slice, Source::Rod)),
        (2, true, (Source::Rod, Source::Slice)),
        (2, false, (Source::Rod, Source::Slice)),
    ];
    for (view, has_design, expected) in rows {
        assert_eq!(sources(view, has_design), expected, "{view} {has_design}");
    }
}

#[test]
fn a_late_picture_of_the_other_view_is_not_shown() {
    on_ui_thread(|| {
        let t = on_a_design();
        let m = t.model();
        let newest = || t.host.preview.painter.newest(PaintTarget::Main);
        let picture = || Ok(SharedPixelBuffer::<Rgba8Pixel>::new(9, 9));
        m.invoke_view_changed(1);
        let key = newest();
        m.invoke_view_changed(0);
        deliver_picture(&t.host, key, picture());
        assert_eq!(m.get_preview_image().size().width, 0);

        m.invoke_view_changed(1);
        deliver_picture(&t.host, newest(), picture());
        assert_eq!(m.get_preview_image().size().width, 9);
        deliver_picture(&t.host, newest(), Err("x".into()));
        assert_eq!(m.get_preview_image().size().width, 9);
        let mut other = newest();
        other.session += 1;
        deliver_picture(&t.host, other, Ok(SharedPixelBuffer::new(5, 5)));
        assert_eq!(m.get_preview_image().size().width, 9);
    });
}

#[test]
fn a_render_starts_once_after_the_last_edit() {
    on_ui_thread(|| {
        let t = on_a_design();
        let m = t.model();
        let asked = || t.host.preview.asked.get();
        assert_eq!(asked(), 1);
        m.invoke_select_layer(t.layer_id(2));
        pump(300);
        let start = asked();
        let size = m.get_size_value();
        for step in [1.0_f32, 2.0, 3.0, 4.0, 5.0] {
            m.invoke_size_changed(size - step);
            pump(50);
        }
        assert_eq!(asked(), start);
        pump(249);
        assert_eq!(asked(), start);
        pump(1);
        assert_eq!(asked(), start + 1);
        pump(1000);
        assert_eq!(asked(), start + 1);
    });
}

#[test]
fn a_render_is_asked_for_what_is_on_screen_when_the_wait_ends() {
    on_ui_thread(|| {
        let t = on_a_design();
        let m = t.model();
        let asked = || t.host.preview.asked.get();
        let size = || t.host.preview.last_size.get();

        m.invoke_view_changed(0);
        m.set_preview_area_width(400.0);
        m.set_preview_area_height(200.0);
        m.invoke_stage_resized();
        pump(300);
        assert_eq!(size(), (320, 160));

        m.invoke_view_changed(1);
        m.set_inset_area_width(200.0);
        m.set_inset_area_height(100.0);
        m.invoke_stage_resized();
        pump(300);
        assert_eq!(size(), (200, 100));

        m.invoke_view_changed(2);
        let before = asked();
        pump(300);
        assert_eq!(asked(), before, "the Crystal view traces nothing");

        with_session(&t.host, |session| {
            session.take_design(StoneOnView::Nothing, None);
        });
        actions::refresh_all(&t.host);
        pump(300);
        assert_eq!(asked(), before, "no design");

        let t = on_a_design();
        let m = t.model();
        let before = t.host.preview.asked.get();
        m.invoke_select_layer(t.layer_id(2));
        m.invoke_size_changed(m.get_size_value() - 1.0);
        m.invoke_cancel();
        m.invoke_discard_confirmed();
        pump(300);
        assert_eq!(t.host.preview.asked.get(), before, "the timer is stopped");
    });
}

#[test]
fn an_edit_stops_the_running_trace_at_once() {
    on_ui_thread(|| {
        let t = on_a_design();
        let m = t.model();
        m.invoke_select_layer(t.layer_id(2));
        pump(300);
        let (ticket, asked) = (t.host.preview.current(), t.host.preview.asked.get());
        m.invoke_size_changed(m.get_size_value() - 1.0);
        assert!(t.host.preview.current() > ticket);
        assert_eq!(t.host.preview.asked.get(), asked);
    });
}

#[test]
fn a_refused_picture_is_named_on_the_stage_and_the_next_one_clears_it() {
    on_ui_thread(|| {
        let t = on_a_design();
        let m = t.model();
        m.invoke_view_changed(2);
        let failures = || {
            t.read(|s| {
                (
                    s.failures.main.clone(),
                    s.failures.inset.clone(),
                    s.failures.outline.clone(),
                )
            })
        };
        let (main, inset, _) = failures();
        let main = main.expect("the main picture was refused");
        let inset = inset.expect("the inset was refused");
        let start = "The picture could not be drawn: the worker thread could not be created";
        assert!(main.starts_with(start) && inset.starts_with(start));
        assert_eq!(m.get_render_notice(), main.as_str());

        let key = |target| t.host.preview.painter.newest(target);
        deliver_picture(
            &t.host,
            key(PaintTarget::Main),
            Ok(SharedPixelBuffer::new(9, 9)),
        );
        assert!(failures().0.is_none());
        assert_eq!(m.get_render_notice(), inset.as_str());
        deliver_picture(
            &t.host,
            key(PaintTarget::Inset),
            Err("The picture could not be drawn.".into()),
        );
        assert_eq!(m.get_render_notice(), "The picture could not be drawn.");
        with_session(&t.host, |session| {
            session.take_design(StoneOnView::Library(2), Some(block_brilliant()));
        });
        assert_eq!(failures(), (None, None, None));
    });
}

#[test]
fn a_refused_outline_is_asked_again_and_a_refused_render_says_why() {
    on_ui_thread(|| {
        let t = on_a_design();
        t.model().invoke_view_changed(0);
        refresh(&t.host);
        pump(300);
        assert!(t.read(|s| s.outline_pending.is_none()));
        assert!(t.read(|s| {
            s.failures.outline.as_deref().is_some_and(|said| {
                said.starts_with("The outline of the stone could not be drawn: ")
            })
        }));
        assert_eq!(t.model().get_render_state(), 0);
        assert!(t.read(|s| {
            s.messages
                .failure()
                .is_some_and(|said| said.starts_with("The preview could not be drawn: "))
        }));

        let key = t.read(|s| outline_key(s, &s.core.visible().0));
        let square = vec![(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
        deliver_outline(&t.host, key, Some(square));
        assert!(t.read(|s| s.failures.outline.is_none() && s.outline.is_some()));
    });
}

#[test]
fn the_stage_shows_one_sentence_by_rank() {
    let text = |message: bool, main: bool, inset: bool, outline: bool, stone_shown: bool| {
        let mut said = StageMessages::default();
        if message {
            said.failed("s".to_owned());
        }
        let failures = StageFailures {
            main: main.then(|| "m".to_owned()),
            inset: inset.then(|| "i".to_owned()),
            outline: outline.then(|| "o".to_owned()),
        };
        stage_text(&said, &failures, stone_shown).to_owned()
    };
    assert_eq!(text(true, true, true, true, true), "s");
    assert_eq!(text(true, true, true, true, false), "m");
    assert_eq!(text(false, true, true, true, true), "m");
    assert_eq!(text(false, false, true, true, true), "i");
    assert_eq!(text(false, false, false, true, false), "o");
    assert_eq!(text(false, false, false, false, true), "");
}
