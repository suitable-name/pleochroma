//! `imported_meet` and `original_notes` through the design file, and the draft path.
//!
//! A design that cannot solve, or has no tiers, still yields a placeholder `.asc`, and its
//! design file keeps every tier. A tier without geometry is refused, not invented.

use super::fixtures::{
    design_text, fully_anchored_design, reopen, simple_design, unsolved_design,
};
use crate::{
    design::{MissingAnchor, TierTarget},
    native::{
        DesignExtras, DesignLoadError, DraftReason, catalogue_asc, design_from_file, design_to_file,
    },
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::{Block, MAX_PLANES, MeetConstraint};

/// `imported_meet`/`original_notes` must be read back from the file when present, not
/// left at whatever `.asc` import alone produced.
#[test]
fn imported_meet_and_original_notes_are_read_back_from_the_file_when_present() {
    let mut design = simple_design();
    // Tier 1 is `MeetExisting` in `simple_design`, so an `.asc` import leaves it without
    // `imported_meet` and `original_notes`. Both are set here, so the test covers reading them
    // back rather than keeping what the import produced.
    design.tiers[1].imported_meet = Some(MeetConstraint::MeetNamed(vec!["Girdle".to_string()]));
    design.tiers[1].original_notes = Some("Meet Girdle".to_string());

    let loaded = reopen(&design);
    assert_eq!(
        loaded.design.tiers[1].imported_meet,
        Some(MeetConstraint::MeetNamed(vec!["Girdle".to_string()]))
    );
    assert_eq!(
        loaded.design.tiers[1].original_notes,
        Some("Meet Girdle".to_string())
    );
}

/// A hand-edited (or otherwise corrupted) design file whose tier lacks
/// `angle_deg`/`indices` must refuse to load rather than silently invent `0.0`/an
/// empty index list, since there is no better geometry to fall back on.
#[test]
fn a_tier_missing_geometry_is_a_load_error_not_a_silent_default() {
    let design = unsolved_design();
    let mut file = design_to_file(&design, None, &DesignExtras::default()).with_draft(true);
    file.tiers[0].angle_deg = None;

    let err = design_from_file(file).expect_err("a tier missing angle_deg must not silently load");
    assert!(matches!(
        err,
        DesignLoadError::TierMissingGeometry { index: 0 }
    ));
}

/// `catalogue_asc` must not error just because `design` does not currently solve: it
/// must fall back to a draft (real angle/indices in the placeholder `.asc`), while the
/// design file keeps the full tier list, so `design_from_str` rebuilds `design.tiers`
/// entirely from the file rather than the placeholder `.asc`'s untrustworthy masts.
#[test]
fn catalogue_asc_falls_back_to_a_draft_when_the_design_does_not_solve() {
    let design = unsolved_design();

    let saved = catalogue_asc(&design, None, None).expect("a draft must not error");
    assert!(saved.draft_reason.is_some());
    assert!(!saved.asc_preserved);

    // The placeholder `.asc` is still well-formed, real angle/indices and all --
    // only its mast is not to be trusted.
    let reparsed = pleochroma_formats::asc::parse_asc(&saved.asc_text).expect("must still parse");
    assert_eq!(reparsed.tiers.len(), 1);
    assert_eq!(reparsed.tiers[0].angle_deg, 30.0);
    assert_eq!(reparsed.tiers[0].indices, vec![0.0, 24.0, 48.0, 72.0]);

    let file = design_to_file(&design, None, &DesignExtras::default()).with_draft(true);
    let loaded = design_from_file(file).expect("must load back");
    assert!(loaded.draft);
    assert_eq!(loaded.design.tiers.len(), 1);
    let tier = &loaded.design.tiers[0];
    assert_eq!(tier.angle_deg, 30.0);
    assert_eq!(tier.indices, vec![0.0, 24.0, 48.0, 72.0]);
    assert_eq!(tier.constraint, MeetConstraint::MeetExisting);
    assert_eq!(
        tier.imported_meet,
        Some(MeetConstraint::MeetNamed(vec!["B".to_string()]))
    );
    assert_eq!(tier.original_notes, Some("Meet B".to_string()));
    assert_eq!(tier.detached, vec![24.0]);
}

/// A line break in the draft reason (a tier name read from a file can hold one) does not
/// make the draft save fail: the header takes the reason on one line, while a raw break is
/// refused by the writer.
#[test]
fn a_line_break_in_the_draft_reason_does_not_fail_the_draft_save() {
    let reason = "unsolved: tier \"A\nB\" has no anchor";
    let write = |note: &str| {
        let mut schedule =
            pleochroma_formats::asc::parse_asc(super::fixtures::SIMPLE_ASC).expect("parses");
        pleochroma_formats::asc::mark_reconstructed(&mut schedule, note);
        pleochroma_formats::asc::to_asc_string(&schedule)
    };
    assert!(
        write(reason).is_err(),
        "the writer refuses a raw line break"
    );
    let note = crate::native::save::header_note(reason);
    assert!(!note.contains('\n') && !note.contains('\r'));
    assert!(write(&note).is_ok());
}

/// Each cause of a draft tells the person who saved what it is and what to do.
#[test]
fn each_draft_reason_gives_its_own_advice() {
    let mut pavilion = unsolved_design();
    pavilion.tiers[0].angle_deg = -30.0;
    let unanchored =
        DraftReason::Unsolved(pavilion.solve().expect_err("no anchor")).advice();
    let mut target = fully_anchored_design();
    target.girdle_diameter_mm = None;
    let id = target.tier_id_at(1).expect("tier");
    target.tier_targets.insert(id, TierTarget::DepthMm(2.8));
    let millimeter =
        DraftReason::Unsolved(target.solve().expect_err("no girdle width")).advice();
    let none = DraftReason::NoTiers.advice();
    let many = DraftReason::TooManyPlanes.advice();

    assert_eq!(
        unanchored,
        "Pavilion has no anchor: set one of its tiers to Center Point, or give one a depth \
         or a girdle thickness."
    );
    assert_eq!(unanchored, MissingAnchor::block_sentence(Block::Pavilion));
    assert_eq!(
        millimeter,
        "A millimeter target needs a girdle width -- set Girdle Width (mm) on the Preform tab."
    );
    assert_eq!(none, "It has no tiers yet. Add the first one to go on.");
    assert_eq!(
        many,
        format!(
            "It has more than {MAX_PLANES} facet planes, which the solver cannot check. \
             Remove facets or split the design."
        )
    );
    for advice in [&unanchored, &millimeter, &none, &many] {
        assert!(advice.ends_with('.') && !advice.ends_with(".."), "{advice}");
        assert!(advice.starts_with(char::is_uppercase), "{advice}");
    }
    for advice in [&millimeter, &none, &many] {
        assert!(
            !advice.contains("anchor") && !advice.contains("scale-reference"),
            "{advice}"
        );
    }
}

/// The header of a tier-less draft says what its one facet is.
#[test]
fn a_draft_without_tiers_says_what_its_facet_is() {
    let design = crate::design::Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    let saved = catalogue_asc(&design, None, None).expect("a tier-less design must write");
    let headers = pleochroma_formats::asc::parse_asc(&saved.asc_text)
        .expect("parses")
        .headers;
    let note = "no tiers yet -- the one facet below is a placeholder, not a real cutting \
                instruction";
    assert!(headers.iter().any(|header| header.contains(note)), "{headers:?}");
    assert!(
        headers.iter().all(|header| !header.contains("reopened")),
        "{headers:?}"
    );
}

/// A design that solves yields an ordinary (non-draft) catalogue `.asc`.
#[test]
fn a_design_that_solves_yields_no_draft_reason() {
    let saved =
        catalogue_asc(&super::fixtures::fully_anchored_design(), None, None).expect("must write");
    assert!(saved.draft_reason.is_none());
}

/// A design with zero tiers produces a catalogue `.asc` that parses back. The design file
/// holds the empty tier list, so the reopened design never trusts the placeholder facet.
#[test]
fn a_tier_less_design_saves_as_a_reopenable_draft() {
    let design = crate::design::Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    assert_eq!(design.tiers.len(), 0);

    let saved = catalogue_asc(&design, None, None).expect("a tier-less design must write");
    assert!(matches!(saved.draft_reason, Some(DraftReason::NoTiers)));
    assert!(!saved.asc_preserved);
    assert!(pleochroma_formats::asc::parse_asc(&saved.asc_text).is_ok());

    let loaded = reopen(&design);
    assert_eq!(loaded.design.tiers.len(), 0);
    assert!(design_text(&design).starts_with("format = \"pleochroma-design\"\nversion = 1\n"));
}
