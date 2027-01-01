use std::{collections::BTreeSet, error::Error, io, path::Path};

use pleochroma::geometry::{
    cuts::StandardGemCuts,
    meet_solver::{
        MeetConstraint, SolveControl, build_reconstructed_schedule, classify_blocks,
        meet_tier_inputs_from_asc, solve_meet_points_with_facts,
    },
    plane::GpuFacetPlane,
};
use pleochroma_formats::asc::{AscSchedule, parse_asc};

pub fn import(path: &Path) -> Result<(AscSchedule, Vec<GpuFacetPlane>), Box<dyn Error>> {
    let text = std::fs::read_to_string(path)?;
    let schedule = parse_asc(&text)?;
    let planes = StandardGemCuts::try_from_asc_schedule(&schedule)?;
    Ok((schedule, planes))
}

pub fn reconstruct(
    schedule: &AscSchedule,
    references: &[(usize, f64)],
) -> Result<AscSchedule, Box<dyn Error>> {
    let mut tiers = meet_tier_inputs_from_asc(schedule);
    let mut supplied = BTreeSet::new();
    for &(index, mast) in references {
        if !supplied.insert(index) {
            return Err(
                io::Error::new(io::ErrorKind::InvalidInput, "duplicate reference tier").into(),
            );
        }
        let tier = tiers
            .get_mut(index)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "unknown reference tier"))?;
        tier.constraint = MeetConstraint::ScaleReference(mast);
    }

    let blocks = classify_blocks(&tiers);
    let mut anchored = Vec::new();
    for (block, tier) in blocks.iter().zip(&tiers) {
        if let MeetConstraint::ScaleReference(mast) = tier.constraint {
            if !mast.is_finite() || mast <= 0.0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "reference mast must be finite and positive",
                )
                .into());
            }
            anchored.push(block);
        }
    }
    for block in &blocks {
        if !anchored.contains(&block) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("missing scale reference for {block:?}"),
            )
            .into());
        }
    }

    let (solved, facts) =
        solve_meet_points_with_facts(schedule.gear_teeth_abs(), &tiers, &SolveControl::default())?;
    for (index, (tier, fact)) in tiers.iter().zip(&facts).enumerate() {
        if matches!(tier.constraint, MeetConstraint::MeetNamed(_)) && !fact.final_named_complete {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("tier {} has an unresolved named meet", index + 1),
            )
            .into());
        }
    }
    Ok(build_reconstructed_schedule(schedule, &solved)?)
}
