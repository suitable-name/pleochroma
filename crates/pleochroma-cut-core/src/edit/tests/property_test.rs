//! Property tests: generated tier lists and generated edit sequences apply, undo and redo
//! exactly, one step at a time.
//!
//! One walk checks every step: after each undo the design equals the design that stood there, and
//! the tier ids equal the ids that stood there; after each redo the design equals the one the
//! forward pass had. Two tests share it: a fixed sequence over generated tier lists (the edits
//! that need a picked corner and a gear change), and sequences of generated edits drawn from the
//! whole vocabulary a design without concave tiers can take.

use super::fixtures::{fresh_design, tier};
use crate::{
    CrystalAxisPlan, PlanRuleOrigin, StoneRenderEffects, SurfaceFinish, SurfaceGrade, TierSurface,
    design::{ConstraintTier, Design, PickedFacet, TierFrosting, TierMeetPick, TierTarget},
    edit::{Edit, History, RemapRounding, ScheduleState},
    material::MaterialSelection,
    native::RiRangeChoice,
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// A small deterministic splitmix64 generator.
struct Rng(u64);

impl Rng {
    const fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..bound` (`0` for an empty range).
    fn below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            usize::try_from(self.next_u64() % bound as u64).unwrap_or(0)
        }
    }

    /// A number in `[0, 1)`.
    const fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    const fn coin(&mut self) -> bool {
        self.next_u64() & 1 == 0
    }
}

/// Synthetic tiers: pavilion angles, whole index-wheel positions, one scale-reference mast each.
fn generate_tiers(rng: &mut Rng) -> Vec<ConstraintTier> {
    let tier_count = 2 + rng.below(3); // 2..=4 tiers
    (0..tier_count)
        .map(|i| {
            let angle = -10.0 - rng.below(60) as f64; // pavilion, -10..-69
            let index_count = 1 + rng.below(4);
            let indices: Vec<f64> = (0..index_count).map(|_| rng.below(96) as f64).collect();
            tier(
                &format!("T{i}"),
                angle,
                MeetConstraint::ScaleReference((i as f64).mul_add(0.05, 0.3)),
                &indices,
            )
        })
        .collect()
}

/// A design on the 96 wheel holding the generated tiers, with ids.
fn generated_design(rng: &mut Rng) -> Design {
    let mut design = fresh_design();
    design.tiers.extend(generate_tiers(rng));
    design.ensure_tier_ids();
    design
}

/// Applies `steps` edits (each drawn by `next` from the design as it stands), then undoes every
/// step and redoes every step, checking the design (and, going back, the tier ids) at each one.
/// `label` names the case in a failure message.
fn walk(
    label: &str,
    mut design: Design,
    steps: usize,
    mut next: impl FnMut(&Design, usize) -> Edit,
) {
    let before = design.clone();
    let mut history = History::new();
    // The design and its ids after each step, starting with `before`: two wrong steps can cancel
    // out over the whole sequence, so every step is checked on its own.
    let mut snapshots = vec![(design.clone(), design.tier_ids.clone())];
    for step in 0..steps {
        let edit = next(&design, step);
        history
            .apply(&mut design, edit.clone())
            .unwrap_or_else(|error| panic!("{label}: step {step} {edit:?} refused: {error}"));
        snapshots.push((design.clone(), design.tier_ids.clone()));
    }
    let after_edits = design.clone();

    for (position, (expected, expected_ids)) in snapshots.iter().enumerate().rev().skip(1) {
        assert!(
            history.undo(&mut design).expect("the undo applies"),
            "{label}: undo must still have a step left"
        );
        assert_eq!(
            design, *expected,
            "{label}: one undo step did not restore the design of position {position}"
        );
        assert_eq!(
            design.tier_ids, *expected_ids,
            "{label}: one undo step did not restore the ids of position {position}"
        );
    }
    assert!(
        !history
            .undo(&mut design)
            .expect("nothing to undo is not an error"),
        "{label}: nothing should be left to undo"
    );
    assert_eq!(
        design, before,
        "{label}: undoing everything must restore the design"
    );

    for (position, (expected, _)) in snapshots.iter().enumerate().skip(1) {
        assert!(
            history.redo(&mut design).expect("the redo applies"),
            "{label}: redo must still have a step left"
        );
        assert_eq!(
            design, *expected,
            "{label}: one redo step did not reproduce the design of position {position}"
        );
    }
    assert!(
        !history
            .redo(&mut design)
            .expect("nothing to redo is not an error"),
        "{label}: nothing should be left to redo"
    );
    assert_eq!(
        design, after_edits,
        "{label}: redoing everything must reproduce the edits"
    );
}

/// Over several generated tier lists, a picked corner, a gear remap with its schedule change and
/// a retarget each apply and undo back to the identical design state, and redo reproduces the
/// fully-edited state.
#[test]
fn a_pick_a_remap_a_schedule_and_a_retarget_invert_exactly_over_generated_tier_lists() {
    for seed in [1u64, 2, 3, 4, 5] {
        let mut rng = Rng(seed);
        let design = generated_design(&mut rng);
        // A picked corner on the generated tiers, so the remap has positions to move.
        let facet = |position: usize| PickedFacet {
            tier: design.tier_id_at(position).expect("every tier has an id"),
            index: design.tiers[position].indices[0],
        };
        let pick = TierMeetPick {
            facets: [facet(0), facet(1), facet(0)],
        };
        let retarget_changes: Vec<(usize, f64, f64)> = design
            .tiers
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.angle_deg, t.angle_deg - 1.5))
            .collect();
        let mut edits = vec![
            Edit::SetTierMeetPick {
                index: 1,
                pick: Some(pick),
            },
            Edit::RemapIndices {
                from_gear: 96,
                to_gear: 80,
                rounding: RemapRounding::Nearest,
            },
            Edit::SetSchedule {
                gear_teeth: 80,
                symmetry_order: 8,
                mirror: seed % 2 == 0,
            },
            Edit::RetargetAngles {
                changes: retarget_changes,
            },
        ]
        .into_iter();
        walk(&format!("seed {seed}"), design.clone(), 4, |_, _| {
            edits.next().expect("four edits for four steps")
        });
    }
}

/// An edit drawn from the whole vocabulary of a design without concave tiers, valid for `design`
/// as it stands. `serial` makes the names of added tiers distinct.
fn generated_edit(design: &Design, rng: &mut Rng, serial: usize) -> Edit {
    let count = design.tiers.len();
    // With no tier to name, only an add can be drawn.
    let kind = if count == 0 { 0 } else { rng.below(26) };
    let index = rng.below(count);
    match kind {
        0..=5 | 19 => tier_list_edit(rng, serial, (kind, index), count),
        20..=25 => finish_edit(design, rng, serial, (kind, index)),
        _ => settings_edit(design, rng, serial, (kind, index)),
    }
}

/// The edits of [`generated_edit`] that change the preform, the render and axis settings, the
/// RI range, and the per-tier surface and picked corner: `kind` and `index` as drawn there.
/// (The generator draws every vocabulary entry a design without concave tiers takes.)
fn finish_edit(
    design: &Design,
    rng: &mut Rng,
    serial: usize,
    (kind, index): (usize, usize),
) -> Edit {
    match kind {
        20 => Edit::SetPreform {
            preform: PreformSpec::block(
                rng.unit().mul_add(2.0, 1.0),
                rng.unit().mul_add(1.5, 0.5),
                rng.unit().mul_add(2.0, 1.0),
            ),
        },
        21 => Edit::SetRenderEffects {
            effects: StoneRenderEffects {
                inclusion_sigma_s: rng.unit().mul_add(0.9, 0.1),
                girdle_frosted: rng.coin(),
                ..StoneRenderEffects::default()
            },
        },
        22 => Edit::SetCrystalAxisPlan {
            plan: rng.coin().then(|| CrystalAxisPlan {
                rule: None,
                origin: PlanRuleOrigin::Design,
                reason: format!("reason {serial}"),
            }),
        },
        23 => Edit::SetTierSurface {
            index,
            surface: rng
                .coin()
                .then(|| TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Commercial))),
        },
        24 => {
            let facet = |position: usize| PickedFacet {
                tier: design.tier_id_at(position).expect("every tier has an id"),
                index: design.tiers[position].indices[0],
            };
            let other = (index + 1) % design.tiers.len();
            Edit::SetTierMeetPick {
                index,
                pick: rng.coin().then(|| TierMeetPick {
                    facets: [facet(other), facet(other), facet(index)],
                }),
            }
        }
        _ => {
            let low = rng.unit().mul_add(0.5, 1.4);
            Edit::SetRiRangeChoice {
                choice: [
                    RiRangeChoice::Designer {
                        low,
                        high: Some(low + 0.1),
                    },
                    RiRangeChoice::Designer { low, high: None },
                    RiRangeChoice::Estimate,
                ][rng.below(3)],
            }
        }
    }
}

/// A tier for an added or modified slot of a generated edit. `serial` makes its name distinct.
fn generated_tier(rng: &mut Rng, serial: usize) -> ConstraintTier {
    tier(
        &format!("N{serial}"),
        -10.0 - rng.below(60) as f64,
        MeetConstraint::ScaleReference(rng.unit().mul_add(0.5, 0.2)),
        &[rng.below(96) as f64, rng.below(96) as f64],
    )
}

/// The edits of [`generated_edit`] that change the tier list or one tier's own fields: `kind` and
/// `index` as drawn there, `count` the number of tiers.
fn tier_list_edit(
    rng: &mut Rng,
    serial: usize,
    (kind, index): (usize, usize),
    count: usize,
) -> Edit {
    match kind {
        0 | 19 => Edit::AddTier {
            index: rng.below(count + 1),
            tier: generated_tier(rng, serial),
        },
        1 => Edit::RemoveTier { index },
        2 => Edit::MoveTier {
            from: index,
            to: rng.below(count),
        },
        3 => Edit::ModifyTier {
            index,
            tier: generated_tier(rng, serial),
        },
        4 => Edit::SetConstraint {
            index,
            constraint: MeetConstraint::ScaleReference(rng.unit().mul_add(0.5, 0.2)),
        },
        _ => Edit::SetIndices {
            index,
            // One whole position and one fractional one, and a detached position.
            indices: vec![rng.below(96) as f64, rng.below(96) as f64 + 0.5],
            detached: vec![rng.below(96) as f64],
        },
    }
}

/// The edits of [`generated_edit`] that change the design's settings, schedule, notes and
/// annotations: `kind` and `index` as drawn there.
fn settings_edit(
    design: &Design,
    rng: &mut Rng,
    serial: usize,
    (kind, index): (usize, usize),
) -> Edit {
    match kind {
        6 => Edit::SetPreformYOffset {
            y_offset: rng.unit() - 0.5,
        },
        7 => Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(rng.unit().mul_add(9.0, 3.0)),
        },
        8 => {
            if rng.coin() {
                Edit::SetDesignText {
                    headers: vec![format!("Header {serial}")],
                    footnotes: vec![format!("Footnote {serial}")],
                }
            } else {
                Edit::SetGearIndexOffset {
                    teeth: rng.unit() * 10.0,
                }
            }
        }
        9 => Edit::SetCheaterOffset {
            index,
            offset_deg: rng.coin().then(|| rng.unit() * 4.0),
        },
        10 => Edit::SetTierNote {
            index,
            note: rng.coin().then(|| format!("note {serial}")),
        },
        11 => Edit::SetTierTarget {
            index,
            target: rng
                .coin()
                .then(|| TierTarget::DepthMm(rng.unit().mul_add(2.0, 0.1))),
        },
        12 => Edit::SetTierFrosting {
            index,
            frosting: rng.coin().then_some(TierFrosting::Tier),
        },
        13 => Edit::RetargetAngles {
            changes: vec![(
                index,
                design.tiers[index].angle_deg,
                design.tiers[index].angle_deg - 1.0 - rng.unit(),
            )],
        },
        14 => Edit::SetSchedule {
            gear_teeth: [96, 80, 120][rng.below(3)],
            symmetry_order: [4, 8][rng.below(2)],
            mirror: rng.coin(),
        },
        15 => Edit::SetMaterial {
            material: Box::new(MaterialSelection {
                name: rng.coin().then(|| "Quartz".to_owned()),
                ..MaterialSelection::none()
            }),
        },
        16 => Edit::Batch(vec![
            Edit::SetTierNote {
                index,
                note: Some(format!("batch note {serial}")),
            },
            Edit::RetargetAngles {
                changes: vec![(
                    index,
                    design.tiers[index].angle_deg,
                    design.tiers[index].angle_deg - 0.5,
                )],
            },
        ]),
        17 => Edit::RemapIndices {
            from_gear: design.meta.gear_teeth,
            to_gear: [48, 64, 100, 192][rng.below(4)],
            rounding: [
                RemapRounding::Nearest,
                RemapRounding::Floor,
                RemapRounding::Ceil,
            ][rng.below(3)],
        },
        _ => {
            let mut state = ScheduleState::of(design);
            state.tiers[index].angle_deg -= 1.0;
            state.meta.headers = vec![format!("Replaced {serial}")];
            Edit::ReplaceSchedule(Box::new(state))
        }
    }
}

/// Sequences of generated edits, drawn from the whole vocabulary of a design without concave
/// tiers in a random order, undo and redo exactly at every step, and the tier ids come back with
/// them. Five seeds of fourteen edits each: a few hundred milliseconds in all, because every
/// design is a handful of tiers and nothing is solved.
#[test]
fn generated_edit_sequences_undo_and_redo_exactly_at_every_step() {
    for seed in [11u64, 12, 13, 14, 15] {
        let mut rng = Rng(seed);
        let design = generated_design(&mut rng);
        walk(&format!("seed {seed}"), design, 14, |current, step| {
            generated_edit(current, &mut rng, step)
        });
    }
}
