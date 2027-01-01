//! What an emptied surface forgets, and what it keeps.

use super::{
    super::{
        clear_strip, close_embedded_session, close_window, drop_embedded, on_session_built,
        refuse_solves, reset_surface, seed_pose, take_retained_pose,
    },
    *,
};
use crate::{
    CompareModel,
    gui::editor::compare::{
        entries::{Entry, NO_PROPOSAL_STATUS, open},
        origins::VariantSide,
        retarget_has_no_proposal,
    },
};
use pleochroma_cut_core::{Edit, InclusionEffects, SurfaceFinish, SurfaceGrade, TierSurface};

const NOTE: &str = "Figures ignore Play-of-Color.";

fn pane_live() -> NewLive {
    NewLive {
        surface: Surface::Embedded,
        ..new_live()
    }
}

#[test]
fn the_note_of_the_last_pair_is_not_shown_over_the_next_one() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        refuse_solves();
        let popped = b.window.global::<CompareModel>();
        let pane = b.ui.global::<CompareModel>();
        let window = handle(Surface::Window).expect("the window");

        popped.set_figures_note(NOTE.into());
        window.with_model(|model| clear_strip(&model));
        assert_eq!(popped.get_figures_note(), "");

        popped.set_figures_note(NOTE.into());
        reset_surface(&window, "");
        assert_eq!(popped.get_figures_note(), "");

        popped.set_figures_note(NOTE.into());
        let pair = [
            VariantSide::fixed(proposal(1), "A".to_owned()),
            VariantSide::fixed(proposal(2), "B".to_owned()),
        ];
        open(&b.deps, Entry::Pair(Box::new(pair)));
        assert_eq!(popped.get_figures_note(), "");
        let not_started = comparison_failed_text(SolveFailure::NotStarted, CompareOrigin::Variants);
        assert_eq!(popped.get_status(), not_started.as_str());

        pane.set_figures_note(NOTE.into());
        drop_embedded("x");
        assert_eq!(pane.get_figures_note(), "");

        popped.set_figures_note(NOTE.into());
        close_window(true);
        assert_eq!(popped.get_figures_note(), "");
        release_all();
    });
}

/// The round brilliant with inclusions, a surface finish, both or neither.
fn with_effects(inclusions: bool, surface: bool) -> Design {
    let mut design = proposal(0);
    if inclusions {
        design.render_effects.inclusions = InclusionEffects::of_preset("Fine Silk");
    }
    if surface {
        design.ensure_tier_ids();
        let index = design
            .tiers
            .iter()
            .position(|tier| tier.name == "Pavilion Main")
            .expect("the standard round brilliant has a Pavilion Main tier");
        design
            .apply_edit(Edit::SetTierSurface {
                index,
                surface: Some(TierSurface::of_tier(SurfaceFinish::of_grade(
                    SurfaceGrade::Prepolish,
                ))),
            })
            .expect("the surface applies");
    }
    design
}

#[test]
fn the_note_names_what_either_side_has_on() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        let pane = b.ui.global::<CompareModel>();
        let rows = [
            ((false, false), (false, false), ""),
            ((true, false), (false, false), "Figures ignore Inclusions."),
            ((false, false), (false, true), "Figures ignore Surface Finish."),
            (
                (true, false),
                (false, true),
                "Figures ignore Inclusions and Surface Finish.",
            ),
        ];
        for (before, after, note) in rows {
            let (id, _) = replace_live(pane_live());
            let mut work = job(1);
            work.sides = (
                Some(side_input(with_effects(before.0, before.1), "before".to_owned())),
                Some(side_input(with_effects(after.0, after.1), "after".to_owned())),
            );
            let (session, metrics) = build_job(work, &|| false).expect("the job builds");
            on_session_built(id, session, metrics);
            assert_eq!(pane.get_figures_note(), note);
        }
        release_all();
    });
}

#[test]
fn a_proposal_that_does_not_solve_keeps_the_camera_of_the_pane() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        let pane = b.ui.global::<CompareModel>();
        let pose = CameraPose {
            yaw: 1.25,
            ..job(1).pose
        };
        let live = || {
            let (id, _) = replace_live(pane_live());
            seed_pose(id, pose);
            pane.set_is_open(true);
        };

        live();
        retarget_has_no_proposal();
        assert!(!pane.get_is_open());
        assert_eq!(pane.get_status(), NO_PROPOSAL_STATUS);
        assert_eq!(take_retained_pose(Surface::Embedded), Some(pose));

        live();
        close_embedded_session();
        assert_eq!(take_retained_pose(Surface::Embedded), None);
        assert_eq!(pane.get_status(), "");

        live();
        retarget_has_no_proposal();
        retarget_has_no_proposal();
        assert_eq!(take_retained_pose(Surface::Embedded), Some(pose));

        release_all();
        let b = bench(proposal(0));
        retarget_has_no_proposal();
        assert_eq!(take_retained_pose(Surface::Embedded), None);
        let pane = b.ui.global::<CompareModel>();
        assert_eq!(pane.get_status(), NO_PROPOSAL_STATUS);
        release_all();
    });
}
