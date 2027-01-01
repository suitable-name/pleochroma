//! A comparison whose request lacks a side.

use super::{
    super::{frames::deliver_frame, on_session_built, refuse_solves},
    *,
};
use crate::{
    CompareModel,
    bridge::pixel_buffer::rgba_image,
    gui::editor::compare::{
        entries::Opening,
        origins::{OpenRequest, RequestSide},
    },
};
use pleochroma_editor::compare_view::origins::ReferenceOffer;
use slint::Model as _;

fn present(label: &str) -> RequestSide {
    RequestSide::Present(Box::new(side_input(proposal(0), label.to_owned())))
}

fn absent(label: &str) -> RequestSide {
    RequestSide::Absent {
        label: label.to_owned(),
    }
}

/// [`job`] with the sides chosen by `keep` (before, after).
fn job_of(keep: (bool, bool)) -> SolveJob {
    let mut work = job(1);
    let (before, after) = work.sides;
    work.sides = (before.filter(|_| keep.0), after.filter(|_| keep.1));
    work
}

#[test]
fn the_model_follows_the_sides_of_the_request() {
    const WAITING: &str = "Waiting for an optimized candidate";
    const NO_SHIFT: &str = "Shift unavailable \u{b7} waiting for its geometry check";
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        refuse_solves();
        let model = b.ui.global::<CompareModel>();
        let rows = [
            (present("current"), absent(WAITING), (true, false), 0),
            (absent(NO_SHIFT), present("candidate"), (false, true), 0),
            (present("shifted"), present("optimized"), (false, false), 2),
        ];
        for (before, after, flags, mode) in rows {
            let labels = (before.label().to_owned(), after.label().to_owned());
            model.set_mode_index(2);
            let request = OpenRequest {
                reference: ReferenceOffer::default(),
                origin: CompareOrigin::Retarget,
                guard: KeepGuard::ViewOnly,
                before,
                after,
            };
            wiring::open_session(
                &b.deps,
                Surface::Embedded,
                request,
                None,
                Opening::Asked,
            )
            .expect("the pane opens");
            assert_eq!(
                (model.get_after_waiting(), model.get_before_unavailable()),
                flags
            );
            assert_eq!(model.get_mode_index(), mode);
            assert_eq!(model.get_before_label().as_str(), labels.0);
            assert_eq!(model.get_after_label().as_str(), labels.1);
        }

        model.set_image_width(320.0);
        model.set_image_height(200.0);
        let build = |keep| {
            let (id, _) = replace_live(NewLive {
                surface: Surface::Embedded,
                origin: CompareOrigin::Retarget,
                ..new_live()
            });
            let (session, metrics) = build_job(job_of(keep), &|| false).expect("the job builds");
            on_session_built(id, session, metrics);
        };
        let generation = || {
            let read = super::super::with_live_on(Surface::Embedded, |live| {
                live.ready.as_ref().map(|ready| ready.frames.generation())
            });
            read.and_then(|(_, generation)| generation)
        };

        model.set_after_waiting(false);
        model.set_keep_problem("".into());
        build((true, false));
        assert!(!model.get_can_keep());
        assert_eq!(model.get_metric_rows().row_count(), 0);
        assert_eq!(model.get_metric_note(), "");
        assert_eq!(model.get_before_label().as_str(), "shifted");
        assert_eq!(model.get_after_label().as_str(), "optimized");
        assert_eq!(generation(), Some(1));

        build((false, false));
        assert_eq!(generation(), Some(0));
        assert_eq!(model.get_status(), "");

        let id = show(
            Surface::Embedded,
            CompareOrigin::Retarget,
            KeepGuard::ViewOnly,
            job_of((true, false)),
        );
        model.set_before_image(slint::Image::default());
        model.set_after_image(rgba_image(Pixels::new(8, 8)));
        deliver_frame(FrameMsg {
            session_id: id,
            generation: 1,
            event: FrameEvent::Solid {
                before: Some(Pixels::new(4, 4)),
                after: None,
                overlay: None,
            },
        });
        assert_eq!(model.get_before_image().size().width, 4);
        assert_eq!(model.get_after_image().size().width, 8);
        release_all();
    });
}
