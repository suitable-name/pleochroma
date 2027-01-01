//! What opening a command's window finds, and the worker bodies that read the stone and build new
//! inputs.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use pleochroma::{geometry::meet_solver::Block, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design,
    explore::{
        BaseAnalysis, index_candidates,
        moves::{
            culet::CULET_ANGLE_STEPS_DEG,
            merge::{self, MERGE_MAX_ANGLE_GAP_DEG, MergeParams},
        },
    },
};
use pleochroma_editor::{
    slider_ranges::format_angle_text, view_model::row_format::full_angle_text,
};

use super::{
    evaluate::evaluate,
    facts::{default_break_angle, lowest_pavilion_angle, pavilion_facets, set_labels},
    types::{
        Choices, Command, Found, OpenResult, Opened, Outcome, Statics, UpdateJob, Verdict,
        start_inputs,
    },
};

/// The most merge partners listed.
const PARTNER_CHOICES: usize = 6;

/// The tiers `merge::build` accepts as partners of `tier`, closest angle first.
pub(super) fn merge_partners(base: &BaseAnalysis, tier: usize) -> Vec<usize> {
    merge_partners_while(base, tier, &AtomicBool::new(false)).unwrap_or_default()
}

pub(super) fn merge_partners_while(
    base: &BaseAnalysis,
    tier: usize,
    cancel: &AtomicBool,
) -> Option<Vec<usize>> {
    let cancelled = || cancel.load(Ordering::Acquire);
    if cancelled() {
        return None;
    }
    let Some(mine) = base.design.tiers.get(tier).map(|held| held.angle_deg) else {
        return Some(Vec::new());
    };
    let block = base.block_of(tier);
    let gap = |other: usize| {
        base.design
            .tiers
            .get(other)
            .map_or(f64::INFINITY, |held| (held.angle_deg - mine).abs())
    };
    let mut near: Vec<usize> = (0..base.tier_count())
        .filter(|&other| {
            other != tier && base.block_of(other) == block && gap(other) <= MERGE_MAX_ANGLE_GAP_DEG
        })
        .collect();
    near.sort_by(|&one, &other| gap(one).total_cmp(&gap(other)).then(one.cmp(&other)));
    let mut partners = Vec::new();
    for other in near {
        if cancelled() {
            return None;
        }
        let params = MergeParams { tier, partner: other };
        if merge::build_while(base, &params, cancel)?.is_ok() {
            partners.push(other);
            if partners.len() == PARTNER_CHOICES {
                break;
            }
        }
    }
    (!cancelled()).then_some(partners)
}

/// What opening Add Culet Facets finds.
fn open_culet(base: &BaseAnalysis) -> Opened {
    let facets = pavilion_facets(base);
    let sets = index_candidates(base, Block::Pavilion, &facets);
    let last = facets
        .last()
        .and_then(|&tier| base.code_of(tier))
        .unwrap_or("the last pavilion tier");
    let angle_text = lowest_pavilion_angle(base).map_or_else(String::new, |lowest| {
        format_angle_text(lowest - CULET_ANGLE_STEPS_DEG[0], "")
    });
    Opened {
        statics: Statics {
            title: Command::Culet.title(None),
            intro: format!(
                "New facets near the culet, cut to a meet point after {last}. Shown as a preview on the stone."
            ),
            partners: Vec::new(),
        },
        choices: Choices {
            labels: vec![set_labels(base, &sets)],
            sets: vec![sets],
            partners: Vec::new(),
        },
        inputs: start_inputs(angle_text, 1),
    }
}

/// What opening Add Break Facets finds.
fn open_break(base: &BaseAnalysis) -> Opened {
    let girdle = base.tiers_of_block(Block::Girdle);
    let pavilion = index_candidates(base, Block::Pavilion, &girdle);
    let crown = index_candidates(base, Block::Crown, &girdle);
    Opened {
        statics: Statics {
            title: Command::Break.title(None),
            intro: "New facets between the girdle and the main facets, cut to a meet point on the girdle line. Shown as a preview on the stone.".to_owned(),
            partners: Vec::new(),
        },
        choices: Choices {
            labels: vec![set_labels(base, &pavilion), set_labels(base, &crown)],
            sets: vec![pavilion, crown],
            partners: Vec::new(),
        },
        inputs: start_inputs(default_break_angle(base, 0), 1),
    }
}

/// What opening Split Tier on `tier` finds.
pub(super) fn open_split(base: &BaseAnalysis, tier: usize) -> Opened {
    let code = base.code_of(tier).unwrap_or("The tier");
    let angle_text = base
        .design
        .tiers
        .get(tier)
        .map_or_else(String::new, |held| full_angle_text(held.angle_deg));
    Opened {
        statics: Statics {
            title: Command::Split.title(base.code_of(tier)),
            intro: format!(
                "Each {code} facet becomes two, turned apart by the tooth offset; both keep {code}'s meet."
            ),
            partners: Vec::new(),
        },
        choices: Choices::none(),
        inputs: start_inputs(angle_text, 1),
    }
}

/// What opening Merge with on `tier` finds.
fn open_merge(base: &BaseAnalysis, tier: usize) -> Opened {
    let code = base.code_of(tier).unwrap_or("The tier");
    let partners = merge_partners(base, tier);
    let labels = partners
        .iter()
        .map(|&other| {
            let angle = base
                .design
                .tiers
                .get(other)
                .map_or(0.0, |held| held.angle_deg.abs());
            format!(
                "{} \u{b7} {angle:.2}\u{b0}",
                base.code_of(other).unwrap_or("tier")
            )
        })
        .collect();
    Opened {
        statics: Statics {
            title: Command::Merge.title(base.code_of(tier)),
            intro: format!(
                "The tier you choose is merged into {code}: one tier with both index sets and the mean angle. Shown as a preview on the stone."
            ),
            partners: labels,
        },
        choices: Choices {
            partners,
            ..Choices::none()
        },
        inputs: start_inputs(String::new(), 1),
    }
}

/// Reads the stone (unless `cached`) and builds the first stone of `command`. Runs on a worker.
pub(super) fn run_open(
    design: &Design,
    material: &GemMaterial,
    specific_gravity: Option<f64>,
    cached: Option<Arc<BaseAnalysis>>,
    command: Command,
    tier: usize,
) -> OpenResult {
    let base = match cached {
        Some(base) => base,
        None => match BaseAnalysis::build(design, material, specific_gravity) {
            Some(base) => Arc::new(base),
            None => return OpenResult::Unreadable,
        },
    };
    let mut opened = match command {
        Command::Culet => open_culet(&base),
        Command::Break => open_break(&base),
        Command::Split => open_split(&base, tier),
        Command::Merge => open_merge(&base, tier),
    };
    let mut outcome = evaluate(&base, command, tier, &opened.choices, &opened.inputs, None);
    if command == Command::Break && is_not_applicable(&outcome) {
        // The pavilion side has no wide main tier: try the crown side before giving up.
        let mut crown = opened.inputs.clone();
        crown.side = 1;
        crown.angle_text = default_break_angle(&base, 1);
        let second = evaluate(&base, command, tier, &opened.choices, &crown, None);
        if !is_not_applicable(&second) {
            opened.inputs = crown;
            outcome = second;
        }
    }
    outcome.reset = true;
    OpenResult::Opened(Box::new(Found {
        base,
        opened,
        outcome,
    }))
}

/// Whether the outcome is a refusal because the command does not apply.
const fn is_not_applicable(outcome: &Outcome) -> bool {
    matches!(&outcome.verdict, Verdict::Refused(refusal) if refusal.not_applicable)
}

/// Builds `job.wanted`. Runs on a worker.
pub(super) fn run_update(job: &UpdateJob) -> Outcome {
    let mut inputs = job.wanted.clone();
    let mut keep = inputs.same_choice(&job.previous).then_some(inputs.meet);
    let reset = if job.command == Command::Break && inputs.side != job.previous.side {
        // The other side has its own index sets and its own first angle.
        inputs.index_set = 0;
        inputs.angle_text = default_break_angle(&job.base, inputs.side);
        keep = None;
        true
    } else {
        false
    };
    let mut outcome = evaluate(
        &job.base,
        job.command,
        job.tier,
        &job.choices,
        &inputs,
        keep,
    );
    outcome.reset = reset;
    outcome
}
