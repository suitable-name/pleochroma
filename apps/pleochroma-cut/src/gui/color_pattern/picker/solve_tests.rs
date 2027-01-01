//! What the picker asks of the solver and of the picture worker, and what it does with the
//! answers.

use super::{After, SolveFor, after, solve_now};
use crate::{
    MessageModel,
    gui::color_pattern::{
        actions,
        colors::{SolveWorker, Solved},
        pictures::{self, Picture},
        preview::PreviewWorker,
        session::with_session,
        test_host,
    },
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};
use std::sync::mpsc;

const FAILED: &str = "This color could not be worked out. Pick another one.";

/// The window with a solver that works until the returned sender is dropped, and pictures that
/// are never answered.
fn held_solver() -> (test_host::TestHost, mpsc::Sender<()>) {
    let (release, gate) = mpsc::channel::<()>();
    let t = test_host::open_with(test_host::solved_session(), move |_| {
        (
            SolveWorker::with_solver(
                |_, _, _, _| {},
                move |_, _, _| {
                    let _ = gate.recv();
                    None
                },
            ),
            PreviewWorker::with_idle_pictures(),
        )
    });
    (t, release)
}

fn pixels(width: u32) -> SharedPixelBuffer<Rgba8Pixel> {
    SharedPixelBuffer::new(width, 2)
}

#[test]
fn the_picker_asks_once_per_degree_and_shows_what_arrives() {
    on_ui_thread(|| {
        let (t, _release) = held_solver();
        let m = t.model();
        let asked = || t.host.preview.pictures.asked.get();
        let id = t.read(|s| s.id);
        let plane = |degree| Picture::Plane { degree };

        m.invoke_open_picker(0);
        m.invoke_picker_lch_changed(50.0, 30.0, 30.0);
        let first = asked();
        assert_eq!(t.read(|s| s.plane_asked), Some(30));
        m.invoke_picker_lch_changed(50.0, 30.0, 30.4);
        assert_eq!(asked(), first);

        pictures::land(&t.host, id, plane(30), pixels(30));
        assert_eq!(m.get_picker_plane().size().width, 30);
        assert_eq!(t.read(|s| s.plane_asked), None);
        pictures::land(&t.host, id, plane(77), pixels(77));
        assert_eq!(m.get_picker_plane().size().width, 30);
        assert!(with_session(&t.host, |s| s.planes.get(77).is_some()).expect("a session"));
        pictures::land(&t.host, id + 1, plane(30), pixels(5));
        assert_eq!(m.get_picker_plane().size().width, 30);
        pictures::land(&t.host, id, Picture::Strip, pixels(280));
        assert_eq!(m.get_picker_hue_strip().size().width, 280);
        assert!(t.read(|s| s.hue_strip.is_some()));

        m.invoke_picker_lch_changed(50.0, 30.0, 200.0);
        assert_eq!(m.get_picker_plane().size().width, 30);
        assert_eq!(asked(), first + 1);
        m.invoke_picker_lch_changed(50.0, 30.0, 30.0);
        assert_eq!(asked(), first + 1);
        m.invoke_picker_cancelled();
        pictures::land(&t.host, id, plane(200), pixels(200));
        assert!(!m.get_picker_open());

        m.invoke_open_picker(0);
        m.invoke_picker_lch_changed(50.0, 30.0, 201.0);
        let before = asked();
        m.invoke_picker_cancelled();
        m.invoke_open_gallery();
        m.invoke_close_gallery();
        m.invoke_open_picker(0);
        m.invoke_picker_lch_changed(50.0, 30.0, 201.0);
        assert!(asked() > before + 1, "the gallery's job replaced the plane");
        assert_eq!(t.read(|s| s.plane_asked), Some(201));
    });
}

#[test]
fn a_release_solves_the_picked_color_once() {
    on_ui_thread(|| {
        let (t, release) = held_solver();
        let m = t.model();
        m.invoke_open_picker(0);
        m.invoke_picker_plane_pointer(0.4, 0.5, 0);
        let before = t.host.solver.asked.get();
        m.invoke_picker_plane_pointer(0.6, 0.5, 2);
        assert_eq!(t.host.solver.asked.get(), before + 1);
        pump(200);
        assert_eq!(t.host.solver.asked.get(), before + 1);
        assert!(m.get_picker_solving());

        m.invoke_picker_lch_changed(50.0, 20.0, 200.0);
        pump(149);
        assert_eq!(t.host.solver.asked.get(), before + 1);
        pump(1);
        assert_eq!(t.host.solver.asked.get(), before + 2);
        drop(release);
    });
}

#[test]
fn a_solved_picker_color_is_not_solved_again() {
    on_ui_thread(|| {
        let (t, _release) = held_solver();
        let m = t.model();
        let asked = || t.host.solver.asked.get();
        let start = asked();
        solve_now(&t.host);
        assert_eq!(asked(), start, "no picker");

        m.invoke_open_picker(0);
        let start = asked();
        let lch = [45.0, 55.0, 20.0];
        with_session(&t.host, |session| {
            session.with_core(|core, ctx| {
                core.take_solved(vec![(lch, vec![[600.0, 40.0, 0.5]])], false, ctx)
            });
            if let Some(state) = session.picker.as_mut() {
                state.lch = lch;
            }
        });
        solve_now(&t.host);
        assert_eq!(asked(), start, "cached");

        // A pattern whose colors are being solved.
        let unsolved = pleochroma_cut_core::material::pattern::template(
            pleochroma_cut_core::material::pattern::TemplateId::Watermelon,
            pleochroma_cut_core::material::pattern::PatternAxis::TABLE_NORMAL,
        );
        let t = test_host::open(crate::gui::color_pattern::session::Session::blank(
            unsolved,
            pleochroma::optics::materials::GemMaterial::sapphire(),
            pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
        ));
        with_session(&t.host, |session| {
            let _ = session.with_core(pleochroma_editor::color_pattern::session::PatternSession::ensure_solved);
        });
        assert!(t.read(|s| s.core.solving()));
        t.model().invoke_open_picker(0);
        let start = t.host.solver.asked.get();
        solve_now(&t.host);
        assert_eq!(t.host.solver.asked.get(), start, "the pattern is being solved");
    });
}

#[test]
fn a_failure_belongs_to_the_request_that_failed() {
    let lch = [45.0, 55.0, 20.0];
    let path = 7.0;
    let pick = SolveFor::Pick(lch);
    let rows = [
        (true, false, SolveFor::Pattern, After::Show),
        (true, true, SolveFor::Pattern, After::Show),
        (false, true, SolveFor::Pattern, After::SolveAgain),
        (false, true, pick, After::Failed),
        (false, true, SolveFor::Pick([45.0, 55.0, 21.0]), After::SolveAgain),
        (false, false, pick, After::SolveAgain),
        // A request is named by the exact bits of its color, as the solve cache is.
        (false, true, SolveFor::Pick([45.0, 55.0, 20.000_000_001]), After::SolveAgain),
    ];
    for (solved, failed, purpose, expected) in rows {
        assert_eq!(
            after(solved, failed, purpose, lch, path),
            expected,
            "{solved} {failed} {purpose:?}"
        );
    }

    on_ui_thread(|| {
        let (t, _release) = held_solver();
        let m = t.model();
        let message = t.host.window.global::<MessageModel>();
        m.invoke_open_picker(0);
        m.invoke_picker_lch_changed(45.0, 55.0, 20.0);
        actions::solve_ended(&t.host, Solved::new(), SolveFor::Pattern, Some("x".into()));
        assert_eq!(message.get_text(), "x");
        assert_ne!(m.get_picker_result_text(), FAILED);

        let picked = t
            .read(|s| s.picker.as_ref().map(|state| state.lch))
            .expect("an open picker");
        actions::solve_ended(
            &t.host,
            Solved::new(),
            SolveFor::Pick(picked),
            Some("y".into()),
        );
        assert_eq!(message.get_text(), "x", "a pick is not told as a message");
        assert_eq!(m.get_picker_result_text(), FAILED);
        m.invoke_picker_lch_changed(44.0, 55.0, 20.0);
        assert_ne!(m.get_picker_result_text(), FAILED);
    });
}
