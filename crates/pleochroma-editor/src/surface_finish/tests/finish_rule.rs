//! How a tier is finished as the Finish switch shows it, and the edit that polishes it.

use pleochroma_cut_core::{Edit, SurfaceFinish, SurfaceGrade, TierFrosting, TierSurface};

use super::session_with_one_tier;
use crate::{
    EditorSession,
    surface_finish::{TierFinish, ground_note, polish_edit, surface_edit, tier_finish},
};

fn session() -> EditorSession {
    session_with_one_tier(&[0.0, 24.0])
}

fn set_surface(session: &mut EditorSession, surface: TierSurface) {
    if let Some(edit) = surface_edit(&session.design, 0, Some(surface)) {
        session.apply(edit).expect("a valid surface");
    }
}

fn set_frosting(session: &mut EditorSession, frosting: TierFrosting) {
    session
        .apply(Edit::SetTierFrosting {
            index: 0,
            frosting: Some(frosting),
        })
        .expect("a valid frosting");
}

fn of_grade(grade: SurfaceGrade) -> SurfaceFinish {
    SurfaceFinish::of_grade(grade)
}

fn rough(grade: SurfaceGrade) -> SurfaceFinish {
    let mut finish = SurfaceFinish::of_grade(grade);
    finish.ground_alpha = Some(0.4);
    finish
}

fn note_of(label: &str) -> String {
    format!("This tier is ground: {label}. Choose Polished or Frosted to change it.")
}

#[test]
fn a_ground_tier_is_not_polished() {
    let whole = || Some(TierFrosting::Tier);
    let mut cases: Vec<(Option<SurfaceFinish>, Option<TierFrosting>, TierFinish, String)> = [
        SurfaceGrade::Ideal,
        SurfaceGrade::Mirror,
        SurfaceGrade::Fine,
        SurfaceGrade::Commercial,
        SurfaceGrade::Prepolish,
        SurfaceGrade::Custom,
    ]
    .into_iter()
    .map(|grade| (Some(of_grade(grade)), None, TierFinish::Polished, String::new()))
    .collect();
    cases.extend([
        (
            Some(of_grade(SurfaceGrade::GroundFine)),
            None,
            TierFinish::Ground,
            note_of("Ground (Fine)"),
        ),
        (
            Some(of_grade(SurfaceGrade::GroundCoarse)),
            None,
            TierFinish::Ground,
            note_of("Ground (Coarse)"),
        ),
        (
            Some(rough(SurfaceGrade::Custom)),
            None,
            TierFinish::Ground,
            note_of("Custom"),
        ),
        (
            Some(rough(SurfaceGrade::Fine)),
            None,
            TierFinish::Polished,
            String::new(),
        ),
        (None, whole(), TierFinish::Frosted, String::new()),
        (
            Some(of_grade(SurfaceGrade::GroundCoarse)),
            whole(),
            TierFinish::Frosted,
            String::new(),
        ),
        (
            Some(of_grade(SurfaceGrade::Fine)),
            whole(),
            TierFinish::Frosted,
            String::new(),
        ),
        (
            None,
            Some(TierFrosting::Facets(vec![24.0])),
            TierFinish::Polished,
            String::new(),
        ),
    ]);
    for (finish, frosting, expected, note) in cases {
        let mut session = session();
        if let Some(finish) = finish {
            set_surface(&mut session, TierSurface::of_tier(finish));
        }
        if let Some(frosting) = frosting.clone() {
            set_frosting(&mut session, frosting);
        }
        let case = format!("{finish:?} {frosting:?}");
        assert_eq!(tier_finish(&session.design, 0), expected, "{case}");
        assert_eq!(ground_note(&session.design, 0), note, "{case}");
        assert_eq!(tier_finish(&session.design, 1), TierFinish::Polished);
        assert_eq!(ground_note(&session.design, 1), "");
    }
}

/// The coarse ground finish with facet 24 on Mirror.
fn coarse_with_mirror_facet() -> TierSurface {
    TierSurface::of_tier(of_grade(SurfaceGrade::GroundCoarse))
        .with_facet(24.0, Some(of_grade(SurfaceGrade::Mirror)), 96.0)
        .expect("a surface")
}

#[test]
fn polish_takes_frosting_and_grinding_away_in_one_step() {
    let mut both = session();
    set_surface(&mut both, coarse_with_mirror_facet());
    set_frosting(&mut both, TierFrosting::Tier);
    let steps = both.history_entries().len();
    let edit = polish_edit(&both.design, 0).expect("an edit");
    both.apply(edit).expect("polished");
    assert_eq!(both.history_entries().len(), steps + 1);
    assert_eq!(
        both.history_entries().last().expect("a step").label,
        "Polish tier P1"
    );
    assert_eq!(tier_finish(&both.design, 0), TierFinish::Polished);
    let facet = both.design.tier_surface(0).expect("the facet stays");
    assert_eq!(
        facet.finish_at_on_gear(24.0, 96.0).grade,
        SurfaceGrade::Mirror
    );
    both.undo().expect("an undo");
    assert_eq!(tier_finish(&both.design, 0), TierFinish::Frosted);
    assert_eq!(
        both.design.tier_surface(0).map(|surface| surface.finish.grade),
        Some(SurfaceGrade::GroundCoarse)
    );

    let unfrost = Edit::SetTierFrosting {
        index: 0,
        frosting: None,
    };
    let mut plain = session();
    assert_eq!(polish_edit(&plain.design, 0), None);
    assert_eq!(polish_edit(&plain.design, 1), None);
    set_surface(
        &mut plain,
        TierSurface::of_tier(of_grade(SurfaceGrade::Commercial)),
    );
    assert_eq!(polish_edit(&plain.design, 0), None);
    for frosting in [TierFrosting::Tier, TierFrosting::Facets(vec![24.0])] {
        let mut frosted = session();
        set_frosting(&mut frosted, frosting);
        assert_eq!(polish_edit(&frosted.design, 0), Some(unfrost.clone()));
    }

    let mut ground = session();
    set_surface(
        &mut ground,
        TierSurface::of_tier(of_grade(SurfaceGrade::GroundCoarse)),
    );
    let edit = polish_edit(&ground.design, 0).expect("an edit");
    assert_eq!(
        edit,
        Edit::SetTierSurface {
            index: 0,
            surface: None
        }
    );
    assert_eq!(edit.describe(&ground.design), "Clear surface finish of P1");

    let mut facets = session();
    set_surface(&mut facets, coarse_with_mirror_facet());
    let edit = polish_edit(&facets.design, 0).expect("an edit");
    let Edit::SetTierSurface {
        surface: Some(surface),
        ..
    } = &edit
    else {
        panic!("not a surface edit: {edit:?}");
    };
    assert_eq!(surface.finish, SurfaceFinish::IDEAL);
    assert_eq!(surface.facets.len(), 1);
    assert_eq!(
        edit.describe(&facets.design),
        "Set surface finish of P1 to Ideal, 1 facet differs"
    );
}
