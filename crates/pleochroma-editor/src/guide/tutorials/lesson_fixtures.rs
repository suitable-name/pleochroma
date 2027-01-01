//! Builders shared by the tutorial tests and the perform walk.

use crate::{EditorSession, guide::tier_position};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Design, Edit, History};

/// Makes `session` the imported design of the adopt lesson's walk: a Star tier added to the Rich
/// Teaching Design, and Crown Main, Star and Pavilion Main carrying the meet their file stated.
pub fn make_imported(session: &mut EditorSession) {
    let mut design = session.design.clone();
    let crown = row_of(&design, "Crown Main");
    let mut star = design.tiers[crown].clone();
    star.name = "Star".to_owned();
    star.angle_deg = 27.0;
    let index = design.tiers.len();
    History::new()
        .apply(&mut design, Edit::AddTier { index, tier: star })
        .expect("the Star tier is added");
    for name in ["Crown Main", "Star", "Pavilion Main"] {
        let row = row_of(&design, name);
        design.tiers[row].imported_meet =
            Some(MeetConstraint::MeetNamed(vec!["Girdle".to_owned()]));
    }
    // Opening a file starts a clean history. Undo must never undo fixture construction.
    session.replace_with(EditorSession::with_history(design, History::new()));
}

fn row_of(design: &Design, name: &str) -> usize {
    tier_position(design, name).unwrap_or_else(|| panic!("the design has no tier called {name:?}"))
}
