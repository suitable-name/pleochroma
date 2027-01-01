//! The library design the Deep Solve recording opens.
//!
//! The lesson adopts one imported meet and then presses Deep Solve. The design therefore needs
//! printed proportions, a meet to adopt, and an Adopt that leaves Deep Solve usable without
//! the warning toast, on which the recorder abandons a video. All of it is asked on the data, so
//! nothing of the choice is seen in the video.

use super::{LessonDesign, MAX_ROWS, Toast, first_adopt_row, toast_after};
use pleochroma_cut_core::History;
use pleochroma_editor::{
    adoption::AdoptionBaseline,
    deep_solve::availability,
    session::{ANGLE_NUDGE_COALESCE_WINDOW, EditorSession},
};

/// The design the Deep Solve lesson opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeepSolvePick {
    /// The library entry id.
    pub id: i32,
    /// The title the library lists.
    pub title: String,
    /// The row of the design among the rows tried, counted from one.
    pub tried: usize,
}

/// Why the lesson does not work on a design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Misfit {
    /// The record cannot be read, or no design can be built from it.
    Unreadable,
    /// Its source printed no proportions.
    NoPrinted,
    /// No pinned tier offers Adopt.
    NothingToAdopt,
    /// Deep Solve stays dim after the Adopt.
    StillDim,
    /// The Adopt fails or ends in the warning toast.
    Warns,
}

/// `None`: the lesson works on it.
fn misfit(found: Option<LessonDesign>) -> Option<Misfit> {
    let Some(LessonDesign { design, printed }) = found else {
        return Some(Misfit::Unreadable);
    };
    let Some(printed) = printed else {
        return Some(Misfit::NoPrinted);
    };
    let Some(row) = first_adopt_row(&design) else {
        return Some(Misfit::NothingToAdopt);
    };
    let mut session = EditorSession::with_history(
        design,
        History::with_coalesce_window(ANGLE_NUDGE_COALESCE_WINDOW),
    );
    let baseline = AdoptionBaseline::capture_one(&session.design, row);
    if !matches!(session.adopt_imported_meet(row), Ok(true)) {
        return Some(Misfit::Warns);
    }
    if !availability(&session.design, Some(&printed)).0 {
        return Some(Misfit::StillDim);
    }
    (toast_after(&baseline, &session.design).0 == Toast::Warning).then_some(Misfit::Warns)
}

/// The first of `rows` (at most [`MAX_ROWS`]) the lesson works on.
///
/// The rows are library entry id and title in the catalog's own order; `load` reads the design
/// of an entry and is not asked for a row behind the one that is taken.
///
/// # Errors
///
/// The library lists no design, or the lesson works on none of the rows tried (the message
/// counts them by the reason).
pub fn deep_solve_design(
    rows: &[(i32, String)],
    load: impl Fn(i32) -> Option<LessonDesign>,
) -> Result<DeepSolvePick, String> {
    if rows.is_empty() {
        return Err("the library lists no design to open".to_owned());
    }
    let tried = rows.len().min(MAX_ROWS);
    let (mut unreadable, mut no_printed, mut nothing, mut dim, mut warns) = (0, 0, 0, 0, 0);
    for (at, (id, title)) in rows.iter().take(tried).enumerate() {
        let count: &mut usize = match misfit(load(*id)) {
            None => {
                return Ok(DeepSolvePick {
                    id: *id,
                    title: title.clone(),
                    tried: at + 1,
                });
            }
            Some(Misfit::Unreadable) => &mut unreadable,
            Some(Misfit::NoPrinted) => &mut no_printed,
            Some(Misfit::NothingToAdopt) => &mut nothing,
            Some(Misfit::StillDim) => &mut dim,
            Some(Misfit::Warns) => &mut warns,
        };
        *count += 1;
    }
    Err(format!(
        "none of the first {tried} designs of the library works for the Deep Solve lesson: \
         {unreadable} could not be read, {no_printed} have no printed proportions, {nothing} have \
         no imported meet to adopt, {dim} leave Deep Solve dim after the Adopt and {warns} end \
         the Adopt in a warning. PLEOCHROMA_HARNESS_LIBRARY must name a library of imported \
         designs with printed proportions"
    ))
}

#[cfg(test)]
mod tests {
    use super::super::plain_template;
    use super::{DeepSolvePick, LessonDesign, Misfit, deep_solve_design, misfit};
    use pleochroma::geometry::{
        meet_solver::{MeetConstraint, SolveStrategy},
        stone_metrics::ExternalProportions,
    };
    use pleochroma_cut_core::Design;
    use std::cell::{Cell, RefCell};

    /// The Standard Round Brilliant, whose table is pinned to `factor` times the depth of the
    /// meet its "file" states.
    fn imported(factor: f64) -> Design {
        let mut design = plain_template();
        let table = design.tiers.len() - 1;
        assert_eq!(design.tiers[table].name, "Table");
        design.tiers[table].constraint = MeetConstraint::MeetExisting;
        let solved = design.solve().expect("the brilliant solves");
        assert_ne!(solved[table].strategy, SolveStrategy::LeastSquaresFallback);
        design.tiers[table].constraint = MeetConstraint::ScaleReference(solved[table].mast * factor);
        design.tiers[table].imported_meet = Some(MeetConstraint::MeetExisting);
        design
    }

    fn printed_figures() -> ExternalProportions {
        ExternalProportions {
            lw: Some(1.0),
            ..Default::default()
        }
    }

    fn with_figures(design: Design) -> LessonDesign {
        LessonDesign {
            design,
            printed: Some(printed_figures()),
        }
    }

    /// One design for each refusal, by the id 1 to 5.
    fn refused(id: i32) -> Option<LessonDesign> {
        match id {
            2 => Some(LessonDesign {
                design: imported(1.0),
                printed: None,
            }),
            3 => Some(with_figures(plain_template())),
            4 => {
                let mut design = imported(1.0);
                let table = design.tiers.len() - 1;
                let MeetConstraint::ScaleReference(mast) = design.tiers[table].constraint else {
                    panic!("the table is pinned");
                };
                design.tiers[table].imported_meet =
                    Some(MeetConstraint::ScaleReference(mast + 0.1));
                Some(with_figures(design))
            }
            5 => Some(with_figures(imported(0.9))),
            _ => None,
        }
    }

    #[test]
    fn a_design_without_printed_proportions_is_passed_over() {
        let rows = [
            (11, "A".to_owned()),
            (12, "B".to_owned()),
            (13, "C".to_owned()),
        ];
        let asked = RefCell::new(Vec::new());
        let pick = deep_solve_design(&rows, |id| {
            asked.borrow_mut().push(id);
            let printed = (id != 11).then(printed_figures);
            Some(LessonDesign {
                design: imported(1.0),
                printed,
            })
        });
        assert_eq!(
            pick,
            Ok(DeepSolvePick {
                id: 12,
                title: "B".into(),
                tried: 2,
            })
        );
        assert_eq!(asked.into_inner(), [11, 12]);
    }

    #[test]
    fn each_reason_a_design_cannot_be_used_is_told() {
        assert_eq!(
            [
                misfit(refused(1)),
                misfit(refused(2)),
                misfit(refused(3)),
                misfit(refused(4)),
                misfit(refused(5)),
                misfit(Some(with_figures(imported(1.0)))),
            ],
            [
                Some(Misfit::Unreadable),
                Some(Misfit::NoPrinted),
                Some(Misfit::NothingToAdopt),
                Some(Misfit::StillDim),
                Some(Misfit::Warns),
                None,
            ]
        );

        let rows: Vec<(i32, String)> = (1..=5).map(|id| (id, format!("row {id}"))).collect();
        assert_eq!(
            deep_solve_design(&rows, refused),
            Err(
                "none of the first 5 designs of the library works for the Deep Solve lesson: \
                 1 could not be read, 1 have no printed proportions, 1 have no imported meet to \
                 adopt, 1 leave Deep Solve dim after the Adopt and 1 end the Adopt in a warning. \
                 PLEOCHROMA_HARNESS_LIBRARY must name a library of imported designs with \
                 printed proportions"
                    .to_owned()
            )
        );

        assert_eq!(
            deep_solve_design(&[], refused),
            Err("the library lists no design to open".to_owned())
        );

        let many: Vec<(i32, String)> = (0..201).map(|id| (id, format!("row {id}"))).collect();
        let calls = Cell::new(0);
        let why = deep_solve_design(&many, |_| {
            calls.set(calls.get() + 1);
            None
        })
        .expect_err("no row can be read");
        assert!(why.starts_with("none of the first 200 designs"), "{why}");
        assert_eq!(calls.get(), 200);
    }
}
