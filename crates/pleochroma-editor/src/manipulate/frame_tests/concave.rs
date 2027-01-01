//! The handles on a design with resolved concave tools: the facet map comes from
//! `handle_map` (flat planes and one facet per tool, the frame's own numbering), so the
//! flat tiers carry handles, a tool facet never does, and a frame the map does not number
//! hides them.

use super::{CROWN_MAIN, Shown, brilliant, pixel, shown_selecting};
use crate::manipulate::target::{DrawnFrame, HandleTarget, ids_aligned, target_for};
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_solid::facet_map::{FacetKind, FacetMap};

/// The fixture's crown tiers (flat tiers 3 and 4, 32 and 40 degrees): in view from above.
const FIXTURE_CROWNS: [usize; 2] = [3, 4];

fn concave_shown() -> (Design, Shown) {
    let design = Design::concave_fixture();
    let shown = shown_selecting(&design, FIXTURE_CROWNS[0]);
    (design, shown)
}

fn tool_ids(map: &FacetMap) -> Vec<u32> {
    (0..map.facet_count())
        .filter(|&id| matches!(map.kind_of(id), FacetKind::Concave { .. }))
        .map(|id| u32::try_from(id).expect("a small facet id"))
        .collect()
}

fn handles_on(
    shown: &Shown,
    design: &Design,
    drawn: DrawnFrame,
    tier: usize,
    remembered: Option<u32>,
) -> Option<HandleTarget> {
    let geometry = shown.frame.geometry.as_ref()?;
    target_for(geometry, drawn, &shown.map, design, tier, remembered, false)
}

/// The flat tiers of a concave design carry handles on their own facets: every anchor
/// lands on the facet the target names unless a tool piece covers it.
#[test]
fn the_flat_tier_handles_show_on_a_design_with_resolved_concave_tools() {
    let (design, shown) = concave_shown();
    let geometry = shown
        .frame
        .geometry
        .as_ref()
        .expect("the frame has geometry");
    assert!(
        !tool_ids(&shown.map).is_empty(),
        "premise: the fixture's tools resolved into facets of the frame"
    );
    assert_eq!(shown.map.facet_count(), geometry.facet_centroids.len());

    // A flat-only map numbers fewer facets than the frame, so it is not aligned and gives
    // no target.
    let masts = shown.frame.solved.clone().expect("the fixture solves");
    let aligned = AlignedMasts::new(&design, &masts).expect("one mast per tier");
    let flat = FacetMap::from_design(&design, &aligned);
    assert!(flat.facet_count() < geometry.facet_centroids.len());
    assert!(!ids_aligned(
        &flat,
        shown.drawn,
        geometry.facet_centroids.len()
    ));
    for tier in FIXTURE_CROWNS {
        assert!(
            target_for(geometry, shown.drawn, &flat, &design, tier, None, false).is_none(),
            "the flat-only map hides the handles of tier {tier}"
        );
    }

    // The facets the pick buffer draws at all, read before any handle code runs.
    let (width, height) = geometry.size;
    let mut drawn = std::collections::BTreeSet::new();
    for y in 0..height {
        for x in 0..width {
            drawn.extend(shown.frame.pick.facet_at(x, y));
        }
    }
    let tools = tool_ids(&shown.map);

    // Every target whose facet is drawn lands on its own facet. The one legitimate exception
    // is a facet whose centroid is covered by a tool piece (a groove wall or a dimple), so the
    // pick there names a tool facet; those are counted apart and nothing else is excused.
    let (mut targets, mut own, mut covered_by_tool) = (0, 0, 0);
    for tier in FIXTURE_CROWNS {
        let mut with_target = 0;
        for &facet in shown.map.facets_of_tier(tier) {
            let Some(target) = handles_on(&shown, &design, shown.drawn, tier, Some(facet)) else {
                continue;
            };
            with_target += 1;
            assert_eq!(target.tier, tier);
            let anchored = target.facet.expect("a flat facet carries the anchor");
            if !drawn.contains(&anchored) {
                continue;
            }
            targets += 1;
            let anchor = target.layout.anchor;
            let picked = shown.frame.pick.facet_at(
                pixel(anchor.x.floor().max(0.0)),
                pixel(anchor.y.floor().max(0.0)),
            );
            if picked == Some(anchored) {
                own += 1;
            } else if picked.is_some_and(|id| tools.contains(&id)) {
                covered_by_tool += 1;
            } else {
                panic!("the anchor of facet {anchored} (tier {tier}) picks {picked:?}");
            }
        }
        assert!(
            with_target >= 1,
            "tier {tier} has no handles on a concave design"
        );
    }
    assert!(own >= 1, "no anchor landed on its own facet");
    assert_eq!(
        own,
        targets - covered_by_tool,
        "{targets} drawn targets, {covered_by_tool} covered by a tool piece"
    );
}

/// A tool facet has no flat tier and so never carries the flat-tier handles, whichever
/// facet was clicked last.
#[test]
fn no_handle_is_placed_on_a_tool_facet() {
    let (design, shown) = concave_shown();
    let tools = tool_ids(&shown.map);
    assert!(!tools.is_empty(), "premise: the design has tool facets");
    for tier in 0..design.tiers.len() {
        for id in shown.map.facets_of_tier(tier) {
            assert!(!tools.contains(id), "tier {tier} owns the tool facet {id}");
        }
    }
    let tier = FIXTURE_CROWNS[0];
    let first = handles_on(&shown, &design, shown.drawn, tier, None).expect("handles");
    for &tool in &tools {
        assert_eq!(shown.map.tier_of(tool as usize), None);
        let remembered =
            handles_on(&shown, &design, shown.drawn, tier, Some(tool)).expect("handles");
        assert_eq!(
            remembered.layout.anchor, first.layout.anchor,
            "the clicked tool facet {tool} must not anchor the handles"
        );
    }
}

/// A frame the map does not number (another stone) or a held-over frame hides the
/// handles instead of landing them on the wrong facet.
#[test]
fn a_held_over_or_renumbered_frame_hides_the_handles() {
    let (design, shown) = concave_shown();
    let tier = FIXTURE_CROWNS[0];
    assert!(
        handles_on(&shown, &design, shown.drawn, tier, None).is_some(),
        "premise: the current frame has handles"
    );
    let held_over = DrawnFrame {
        held_over: true,
        ..shown.drawn
    };
    assert!(handles_on(&shown, &design, held_over, tier, None).is_none());

    let other = shown_selecting(&brilliant(), CROWN_MAIN).drawn;
    assert_ne!(other.numbering, shown.drawn.numbering);
    assert!(handles_on(&shown, &design, other, tier, None).is_none());
}
