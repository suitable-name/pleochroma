//! The validation-banner text and the viewport's plane and tool data for a design.
//!
//! [`status_text_and_is_problem`] and [`status_text_and_is_problem_from_solved`] turn a design (or
//! an already-solved mast list) into the one-sentence verdict of the Edit tab's banner.
//! [`design_to_gpu_planes`], [`design_to_gpu_geometry`] and [`tier_matches_filter`] are helpers
//! for the viewport and the tier table's filter. Banner sentences use the same tier number
//! and shown name as the table and the solid preview, for example `tier 5 (G1)`.

use crate::{
    solve_policy,
    tier_label::{flat_labels, numbered_label_in},
};
use pleochroma::geometry::{
    GpuFacetPlane, ToolPrimitive,
    meet_solver::SolvedTier,
    stone_metrics::{
        SolidMetrics, SolidStatus, build_solid_mesh_and_measure, build_solid_mesh_geom, mesh_volume,
    },
};
use pleochroma_cut_core::{
    Design, DesignSolveError, degenerate_suspects,
    design::{ConcaveResolveError, ToolPlacements},
};
use pleochroma_solid::mesh_cache::{degenerate_sentence, incomplete_sentence, unbounded_sentence};

/// The sentence for [`SolidStatus::Unbounded`]'s `escaping` planes: the solid crate's, with each
/// plane named by the tier that contributed it ([`Design::tier_for_plane_index`]) and
/// `"The preform"` for a plane no tier claims. No plane index reaches the user.
fn unbounded_text(
    design: &Design,
    masts: &pleochroma_cut_core::AlignedMasts<'_>,
    escaping: &[usize],
) -> String {
    let labels = flat_labels(&design.tiers);
    let names: Vec<String> = escaping
        .iter()
        .map(|&plane_index| {
            design
                .tier_for_plane_index_aligned(masts, plane_index)
                .map_or_else(
                    || "The preform".to_string(),
                    |tier_index| numbered_label_in(design, &labels, tier_index),
                )
        })
        .collect();
    unbounded_sentence(&names)
}

/// [`SolidStatus::Degenerate`]'s suspect tiers ([`pleochroma_cut_core::degenerate_suspects`])
/// as a trailing sentence, e.g. `" Check tier 5 (Girdle), tier 8 (P4)."`. Empty when none is suspect.
fn degenerate_suspects_note(design: &Design, solved: &[SolvedTier]) -> String {
    let suspects = degenerate_suspects(solved);
    if suspects.is_empty() {
        return String::new();
    }
    let labels = flat_labels(&design.tiers);
    let names: Vec<String> = suspects
        .into_iter()
        .map(|index| numbered_label_in(design, &labels, index))
        .collect();
    format!(" Check {}.", names.join(", "))
}

/// Use the carved volume when tools resolve and leave a closed stone.
fn carved_volume(
    design: &Design,
    solved: &[SolvedTier],
    flat: SolidMetrics,
) -> Result<SolidMetrics, String> {
    if design.concave_tiers.is_empty() {
        return Ok(flat);
    }
    let (planes, tools, _) = match design.geometry_from_solved(solved) {
        Ok(geometry) => geometry,
        Err(ConcaveResolveError::Incomplete(reason)) => return Err(incomplete_sentence(reason)),
        Err(_) => return Ok(flat),
    };
    if tools.is_empty() {
        return Ok(flat);
    }
    metrics_after_carving(flat, build_solid_mesh_geom(&planes, &tools))
}

fn metrics_after_carving(flat: SolidMetrics, carved: SolidStatus) -> Result<SolidMetrics, String> {
    match carved {
        SolidStatus::Closed(mesh) => Ok(SolidMetrics {
            volume: mesh_volume(&mesh),
            ..flat
        }),
        SolidStatus::Incomplete { reason } => Err(incomplete_sentence(reason)),
        SolidStatus::Degenerate { .. } => Err("The carved solid has no usable volume.".into()),
        SolidStatus::Unbounded { .. } => Err("The carved facets do not close the stone.".into()),
    }
}

/// GemCad/GemCutStudio-style proportion ratios from `m`: `L/W`, `H/W`, and `C/W`/`P/W` where a
/// live girdle facet exists. The ratios are dimensionless, so they carry no unit.
///
/// `mm_per_unit` ([`Design::mm_per_unit_from_solved`]'s scale, `Some` only with a girdle width) adds the
/// absolute width (the caliper width the scale is anchored on, so it equals the girdle width)
/// and total height in millimetres. `None` omits that clause rather than show
/// model units beside millimetres. Returns `""` for a solid with no width.
pub(super) fn external_proportions_note(m: &SolidMetrics, mm_per_unit: Option<f64>) -> String {
    if m.width_axis <= 0.0 {
        return String::new();
    }
    let mut parts = vec![
        format!("L/W {:.3}", m.length_axis / m.width_axis),
        format!("H/W {:.3}", m.total_height / m.width_axis),
    ];
    if let Some(c) = m.crown_height {
        parts.push(format!("C/W {:.3}", c / m.width_axis));
    }
    if let Some(p) = m.pavilion_depth {
        parts.push(format!("P/W {:.3}", p / m.width_axis));
    }
    if let Some(mm) = mm_per_unit {
        parts.push(format!(
            "{:.2} x {:.2} mm",
            m.width_caliper * mm,
            m.total_height * mm
        ));
    }
    format!(", {}", parts.join(", "))
}

/// [`Design::status`] as the Edit tab's validation banner text, and whether it is a problem
/// (red) or all clear (green).
///
/// Each branch is one sentence, the solid crate's own ([`unbounded_sentence`] and
/// [`degenerate_sentence`]). `Unbounded` and `Degenerate` name the responsible tiers (see
/// [`unbounded_text`] and [`degenerate_suspects_note`]). `Unbounded` is practically
/// unreachable, since the preform caps every direction, but it still gets a message. A design
/// over the plane cap always shows the plane-cap sentence of
/// [`solve_policy::too_many_planes_message`] instead.
#[must_use]
pub fn status_text_and_is_problem(design: &Design) -> (String, bool) {
    // One solve shared by every figure; `design.status()` and `measure()` would each solve again.
    status_text_and_is_problem_from_result(design, &design.solve())
}

/// [`status_text_and_is_problem`] for a caller that already ran [`Design::solve`].
///
/// `Ok` is [`status_text_and_is_problem_from_solved`]. `Err` shows the failure's own sentence
/// (for example [`pleochroma_cut_core::MissingAnchor`]'s remedy) as a problem, without solving
/// the design again. The tierless check runs first.
#[must_use]
pub fn status_text_and_is_problem_from_result(
    design: &Design,
    solved: &Result<Vec<SolvedTier>, DesignSolveError>,
) -> (String, bool) {
    if design.tiers.is_empty() {
        return ("Preform only. Add tiers.".to_string(), false);
    }
    match solved {
        Ok(solved) => status_text_and_is_problem_from_solved(design, solved),
        // `MissingAnchor`'s `Display` is already one complete sentence per named block.
        Err(failure) => (failure.to_string(), true),
    }
}

/// [`status_text_and_is_problem`] for a caller that already has an up-to-date `solved` mast list.
///
/// Only a complete solve can supply measurements. A length mismatch reports
/// the mismatch sentence. An unresolved row reports its failure before meshing.
#[must_use]
pub fn status_text_and_is_problem_from_solved(
    design: &Design,
    solved: &[SolvedTier],
) -> (String, bool) {
    // See `status_text_and_is_problem`'s identical guard just above.
    if design.tiers.is_empty() {
        return ("Preform only. Add tiers.".to_string(), false);
    }
    // The fallback can preserve anchors, but its list cannot describe a solid.
    if let Some(message) = solve_policy::too_many_planes_message(design) {
        return (message, true);
    }
    let masts = match pleochroma_cut_core::AlignedMasts::try_new(design, solved) {
        Ok(masts) => masts,
        Err(mismatch) => return (mismatch.to_string(), true),
    };
    if !solve_policy::usable_geometry(design, solved) {
        let over_cap = design.exceeds_plane_cap();
        let reason = solved
            .iter()
            .enumerate()
            .find_map(|(index, tier)| solve_policy::mast_failure(design, index, tier, over_cap));
        return (
            reason
                .unwrap_or("Check the tier depths and solve again.")
                .to_string(),
            true,
        );
    }
    let planes = design.planes_from_aligned(&masts);
    let (status, metrics) = build_solid_mesh_and_measure(&planes);
    describe_solid(design, &masts, solved, status, metrics)
}

fn describe_solid(
    design: &Design,
    masts: &pleochroma_cut_core::AlignedMasts<'_>,
    solved: &[SolvedTier],
    status: SolidStatus,
    metrics: Option<SolidMetrics>,
) -> (String, bool) {
    match status {
        SolidStatus::Incomplete { reason } => (incomplete_sentence(reason), true),
        SolidStatus::Closed(_) => {
            let carved = metrics
                .map(|flat| carved_volume(design, solved, flat))
                .transpose();
            let measured = match carved {
                Ok(measured) => measured,
                Err(message) => return (message, true),
            };
            let mm_per_unit = design.mm_per_unit_from_solved(solved);
            let volume_note = measured.map_or_default(|m| {
                format!(
                    " \u{b7} volume {:.4} (model units\u{b3}){}",
                    m.volume,
                    external_proportions_note(&m, mm_per_unit)
                )
            });
            (format!("Closed solid{volume_note}."), false)
        }
        SolidStatus::Degenerate { vertex_count, .. } => {
            // The solid crate's sentence, so every front end words it the same way.
            let suspects_note = degenerate_suspects_note(design, solved);
            (
                format!("{}{suspects_note}", degenerate_sentence(vertex_count)),
                true,
            )
        }
        SolidStatus::Unbounded { escaping } => (unbounded_text(design, masts, &escaping), true),
    }
}

/// The plane arrangement of `design` as the `GpuFacetPlane`s the viewport draws, with the
/// offset negated to match the viewport's convention.
///
/// A solve error or incomplete mast list gives no geometry.
#[must_use]
pub fn design_to_gpu_planes(design: &Design) -> Vec<GpuFacetPlane> {
    design
        .solve()
        .map_or_default(|solved| solve_policy::design_to_gpu_planes_from_solved(design, &solved))
}

/// [`design_to_gpu_planes`] plus the design's concave tools and their placements.
///
/// The tools come from the design's own solve ([`Design::concave_tools_from_solved`]). A design
/// without concave tiers returns no tools and does not solve again. If the design does not
/// solve, or its concave tiers do not resolve, the tools are empty too: the flat stone alone is
/// shown rather than a partial set of tools.
#[must_use]
pub fn design_to_gpu_geometry(
    design: &Design,
) -> (Vec<GpuFacetPlane>, Vec<ToolPrimitive>, ToolPlacements) {
    let Ok(solved) = design.solve() else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let planes = solve_policy::design_to_gpu_planes_from_solved(design, &solved);
    if planes.is_empty() || design.concave_tiers.is_empty() {
        return (planes, Vec::new(), Vec::new());
    }
    let (tools, placements) = design
        .concave_tools_from_solved(&solved)
        .unwrap_or_default();
    (planes, tools, placements)
}

/// Whether `haystack` contains `filter`, ignoring case: the tier search box's test.
///
/// An empty `filter` always matches. Slint has no substring operation, so the filter runs here.
#[must_use]
pub fn tier_matches_filter(haystack: &str, filter: &str) -> bool {
    let filter = filter.trim();
    if filter.is_empty() {
        return true;
    }
    haystack.to_lowercase().contains(&filter.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EditorSession;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit};

    /// A solved design with the named tiers `Girdle` (tier 1) and `Crown` (tier 2).
    fn two_named_tiers() -> (Design, Vec<SolvedTier>) {
        let mut session = EditorSession::fresh();
        for (index, (name, angle_deg)) in
            [("Girdle", -41.0), ("Crown", 41.0)].into_iter().enumerate()
        {
            session
                .apply(Edit::AddTier {
                    index,
                    tier: ConstraintTier {
                        angle_deg,
                        name: name.to_string(),
                        indices: vec![0.0, 24.0],
                        constraint: MeetConstraint::ScaleReference(0.65),
                        imported_meet: None,
                        original_notes: None,
                        detached: Vec::new(),
                    },
                })
                .unwrap();
        }
        let solved = session.design.solve().expect("both tiers are pinned");
        (session.design, solved)
    }

    /// The banner shows the solid crate's sentence for an escaping tier and for several, each
    /// named by its tier and never by a plane index. The old wording ("Unbounded: ... never
    /// close the solid") was a second copy of it.
    #[test]
    fn the_unbounded_banner_is_the_solid_crates_sentence() {
        let (design, solved) = two_named_tiers();
        let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).unwrap();
        let planes = design.planes_from_aligned(&masts).len();
        let owner = |tier: usize| {
            (0..planes)
                .find(|&plane| design.tier_for_plane_index_aligned(&masts, plane) == Some(tier))
                .expect("a plane of the tier")
        };
        let one = unbounded_text(&design, &masts, &[owner(0)]);
        assert_eq!(one, "Tier 1 (Girdle) does not close the stone.");
        assert_eq!(one, unbounded_sentence(&["tier 1 (Girdle)".to_string()]));

        let several = unbounded_text(&design, &masts, &[owner(0), owner(1)]);
        assert_eq!(
            several,
            "Tier 1 (Girdle) and tier 2 (Crown) do not close the stone."
        );
        for text in [&one, &several] {
            assert!(
                !text.contains("never close") && !text.contains("plane "),
                "{text}"
            );
        }
        // No plane at all: the sentence names none.
        assert_eq!(
            unbounded_text(&design, &masts, &[]),
            unbounded_sentence(&[])
        );
    }

    #[test]
    fn both_banner_sentences_show_blank_and_legacy_tiers_by_code() {
        let (mut design, mut solved) = two_named_tiers();
        design.tiers[0].name.clear();
        "A".clone_into(&mut design.tiers[1].name);
        let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).unwrap();
        let planes = design.planes_from_aligned(&masts).len();
        let owner = |tier| {
            (0..planes)
                .find(|&plane| design.tier_for_plane_index_aligned(&masts, plane) == Some(tier))
                .expect("each tier has a plane")
        };
        let (text, count) = crate::tier_label::probe::count_computations(|| {
            unbounded_text(&design, &masts, &[owner(0), owner(1), owner(0)])
        });
        assert_eq!(text, "Tier 1 (P1) and tier 2 (C1) do not close the stone.");
        assert_eq!(count, 1);
        assert_eq!(degenerate_suspects_note(&design, &solved), "");
        for tier in &mut solved {
            tier.strategy = pleochroma::geometry::meet_solver::SolveStrategy::Failed;
        }
        let (note, count) = crate::tier_label::probe::count_computations(|| {
            degenerate_suspects_note(&design, &solved)
        });
        assert_eq!(note, " Check tier 1 (P1), tier 2 (C1).");
        assert_eq!(count, 1);
    }

    #[test]
    fn incomplete_reconstruction_reports_a_problem_without_volume() {
        use pleochroma::geometry::stone_metrics::SolidIncompleteReason;

        let (design, solved) = two_named_tiers();
        let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).unwrap();
        let reason = SolidIncompleteReason::ResourceLimit;
        let metrics = build_solid_mesh_and_measure(&design.planes_from_aligned(&masts)).1;
        assert!(
            metrics.is_some(),
            "the reference design has a measured volume"
        );
        let (text, is_problem) = describe_solid(
            &design,
            &masts,
            &solved,
            SolidStatus::Incomplete { reason },
            metrics,
        );
        assert!(is_problem);
        assert_eq!(text, incomplete_sentence(reason));
        assert!(!text.contains("volume"), "{text}");
    }

    #[test]
    fn a_tool_placement_refusal_cannot_reuse_the_flat_volume() {
        use pleochroma::geometry::{brep::MAX_PLANES, stone_metrics::SolidIncompleteReason};

        let mut design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture pins every mast");
        let (closed, flat) = build_solid_mesh_and_measure(&design.planes_from_solved(&solved));
        assert!(matches!(&closed, SolidStatus::Closed(_)));
        assert!(flat.is_some());

        let teeth = i32::try_from(MAX_PLANES + 32).expect("the plane limit fits i32");
        design.meta.gear_teeth = teeth;
        let detached = design.tiers[0].detached.clone();
        design
            .apply_edit(Edit::SetIndices {
                index: 0,
                indices: (0..teeth).map(f64::from).collect(),
                detached,
            })
            .expect("the indices are finite");
        let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).unwrap();
        let (text, problem) = describe_solid(&design, &masts, &solved, closed, flat);
        assert!(problem);
        assert_eq!(
            text,
            incomplete_sentence(SolidIncompleteReason::ResourceLimit)
        );
    }

    #[test]
    fn a_carving_that_leaves_no_solid_cannot_reuse_the_flat_volume() {
        let (design, solved) = two_named_tiers();
        let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).unwrap();
        let (closed, flat) = build_solid_mesh_and_measure(&design.planes_from_aligned(&masts));
        let flat = flat.expect("closed reference solid");
        assert!(metrics_after_carving(flat, closed).unwrap().volume > 0.0);

        let vanished = SolidStatus::Degenerate {
            vertex_count: 0,
            volume: Some(0.0),
        };
        assert_eq!(
            metrics_after_carving(flat, vanished).expect_err("no usable carved volume"),
            "The carved solid has no usable volume.",
        );
        let open = SolidStatus::Unbounded { escaping: vec![] };
        assert_eq!(
            metrics_after_carving(flat, open).expect_err("no closed carved solid"),
            "The carved facets do not close the stone.",
        );
    }

    #[test]
    fn a_short_mast_list_is_a_problem_line() {
        let (design, solved) = two_named_tiers();
        let short = &solved[..solved.len() - 1];
        let (text, is_problem) = status_text_and_is_problem_from_solved(&design, short);
        assert!(is_problem);
        assert!(!text.starts_with("Closed solid"), "{text}");
    }

    #[test]
    fn status_from_result_matches_the_solving_form_for_failed_and_solved_designs() {
        let failing = crate::view_model::tests::one_tier_design(MeetConstraint::MeetExisting);
        let failed = failing.solve();
        assert!(failed.is_err(), "an unanchored design must fail to solve");
        let (text, is_problem) = status_text_and_is_problem_from_result(&failing, &failed);
        assert!(is_problem);
        assert_eq!((text, is_problem), status_text_and_is_problem(&failing));

        let solving =
            crate::view_model::tests::one_tier_design(MeetConstraint::ScaleReference(0.65));
        let solved = solving.solve();
        assert_eq!(
            status_text_and_is_problem_from_result(&solving, &solved),
            status_text_and_is_problem_from_solved(&solving, solved.as_ref().unwrap())
        );
        assert_eq!(
            status_text_and_is_problem_from_result(&solving, &solved),
            status_text_and_is_problem(&solving)
        );
    }

    #[test]
    fn status_from_result_keeps_the_tierless_guard_first() {
        let bare = EditorSession::fresh().design;
        assert_eq!(
            status_text_and_is_problem_from_result(&bare, &bare.solve()),
            ("Preform only. Add tiers.".to_string(), false)
        );
    }
}
