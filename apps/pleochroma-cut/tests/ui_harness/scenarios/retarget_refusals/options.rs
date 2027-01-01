//! Independent expectations for the controlled search and its picked geometry.

use crate::support::Ctx;
use pleochroma_cut::{MainWindow, RetargetModel};
use pleochroma_cut_core::{Design, material::MaterialSelection};
use pleochroma_editor::{
    material_lookup::design_stone_material,
    retarget::{
        CrownShift, RetargetPlan,
        check::{CheckInputs, GirdleAllowance, MetricsRequest, check_retarget},
        plan::build_plan_at,
    },
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// Small fractions of the nominal Shift move. The first is later refused by the one-shot fault;
/// the third has an inconsistent authored mast pin.
pub(super) const OPTIONS: [(u32, bool); 4] = [(2, true), (4, true), (6, false), (8, true)];
pub(super) const ELIGIBLE: [bool; 4] = [false, true, false, true];

/// The original tier positions and signed angles of every independent tier.
pub(super) type Angles = Vec<(usize, f64)>;

/// Checks the four authored requests before Search or either fault is armed. The geometry-only
/// check resolves the same meets as the worker's measured check. It never uses the worker's
/// candidates, ranks or edit slot, so a pick can be compared with the geometry intended for it.
pub(super) fn expected_angles(
    ui: &MainWindow,
    design: &Design,
    target_name: &str,
) -> Result<[Angles; 4], String> {
    let model = ui.global::<RetargetModel>();
    let crown = CrownShift {
        fraction: f64::from(model.get_crown_fraction()),
        scale_by_ratio: model.get_scale_crown_by_ratio(),
        follow_pavilion: model.get_crown_follows_pavilion(),
    };
    let source_index = if design.material.name.as_deref().is_some_and(|name| !name.trim().is_empty())
        || design.material.refractive_index_override.is_some()
    {
        design_stone_material(design, &[])
            .map_err(|error| error.sentence())?
            .n_d()
    } else {
        design.meta.refractive_index
    };
    let mut target_design = design.clone();
    target_design.material = MaterialSelection {
        name: Some(target_name.to_owned()),
        ..MaterialSelection::default()
    };
    let target = design_stone_material(&target_design, &[]).map_err(|error| error.sentence())?;
    let whole = build_plan_at(design, source_index, &target, crown, 1.0)
        .map_err(|error| error.to_string())?;
    let girdle = model.get_girdle_allowance().then(GirdleAllowance::standard);
    let [first, second, third, fourth] =
        OPTIONS.map(|(percent, _)| checked_angles(design, &whole, girdle, percent));
    let angles = [first?, second?, third?, fourth?];
    let text = angles.each_ref().map(|angles| shown_angles(angles));
    if (0..text.len()).any(|index| text[..index].contains(&text[index])) {
        return Err(format!("the controlled search needs four distinct visible geometries: {text:?}"));
    }
    Ok(angles)
}

fn checked_angles(
    design: &Design,
    whole: &RetargetPlan,
    girdle: Option<GirdleAllowance>,
    percent: u32,
) -> Result<Angles, String> {
    let moves = whole.moving_angles_at(f64::from(percent) / 100.0);
    if moves.is_empty() {
        return Err(format!("the fixture requests no angle changes at {percent}%"));
    }
    let partial = whole.with_angles(design, &moves);
    let checked = check_retarget(&CheckInputs {
        girdle,
        design,
        plan: &partial,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    });
    // Even the future refused choices must validate before either fault is applied.
    checked.validated_edit(design).map_err(|why| format!("the intact {percent}% fixture: {why}"))?;
    let projected = checked.candidate.ok_or_else(|| format!("no projected {percent}% fixture"))?;
    let angles = whole.rows.iter().filter(|row| row.moves).map(|row| {
        projected.tiers.get(row.tier_index)
            .map(|tier| (row.tier_index, tier.angle_deg))
            .ok_or_else(|| format!("the {percent}% fixture lost tier {}", row.tier_index))
    }).collect::<Result<Angles, _>>()?;
    if !angles.iter().any(|&(index, angle)| {
        design.tiers.get(index).is_some_and(|tier| {
            angle.is_sign_negative() == tier.angle_deg.is_sign_negative()
                && (tier.angle_deg - angle).abs() > 1e-6
        })
    }) {
        return Err(format!("the projected {percent}% fixture did not turn a signed angle"));
    }
    Ok(angles)
}

fn shown_angles(angles: &[(usize, f64)]) -> Vec<(usize, String)> {
    angles
        .iter()
        .map(|&(tier, angle)| (tier, format!("{:.2}°", angle.abs())))
        .collect()
}

#[derive(Clone, Debug)]
struct OptionRow {
    rank: i32,
    id: String,
    valid: bool,
    verdict: String,
}

#[derive(Clone, Debug)]
pub(super) struct OptionList {
    rows: Vec<OptionRow>,
    pub(super) summary: String,
    selected: i32,
    selected_id: Option<String>,
    selected_angles: Vec<(usize, String)>,
    apply: Option<bool>,
}

pub(super) fn wanted_list(selected: usize, angles: &[(usize, f64)]) -> OptionList {
    let rows: Vec<_> = (1..)
        .zip(OPTIONS.iter().zip(ELIGIBLE))
        .map(|(rank, (&(percent, _), valid))| OptionRow {
            rank,
            id: format!("Part of the Shift change ({percent} %)"),
            valid,
            verdict: if valid { "Valid" } else { "Not valid" }.to_owned(),
        })
        .collect();
    let count = ELIGIBLE.iter().filter(|valid| **valid).count();
    let selected_id = rows.get(selected).map(|row| row.id.clone());
    OptionList {
        rows,
        summary: format!("{count} valid candidates, "),
        selected: i32::try_from(selected).unwrap_or(-1),
        selected_id,
        selected_angles: shown_angles(angles),
        apply: ELIGIBLE.get(selected).copied(),
    }
}

pub(super) fn shown_list(ctx: &Ctx<'_>, ui: &MainWindow, tiers: &[(usize, f64)]) -> OptionList {
    let model = ui.global::<RetargetModel>();
    let apply = ctx
        .app
        .main_view()
        .by_label("Apply")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .and_then(|button| button.accessible_enabled());
    let rows: Vec<_> = model
        .get_candidates()
        .iter()
        .map(|row| OptionRow {
            rank: row.rank,
            id: row.label.to_string(),
            valid: row.valid,
            verdict: row.verdict.to_string(),
        })
        .collect();
    let selected = model.get_selected_candidate();
    let selected_id = usize::try_from(selected)
        .ok()
        .and_then(|index| rows.get(index))
        .map(|row| row.id.clone());
    let selected_angles = model
        .get_rows()
        .iter()
        .filter_map(|row| {
            let tier = usize::try_from(row.tier_index).ok()?;
            tiers
                .iter()
                .any(|&(index, _)| index == tier)
                .then(|| (tier, row.new_angle.to_string()))
        })
        .collect();
    OptionList {
        rows,
        summary: model.get_search_summary().to_string(),
        selected,
        selected_id,
        selected_angles,
        apply,
    }
}

/// Compares the presentation against the input-derived identities, eligibility and angles.
pub(super) fn list_faults(seen: &OptionList, wanted: &OptionList) -> Vec<&'static str> {
    let column = |list: &OptionList, of: fn(&OptionRow) -> String| -> Vec<String> {
        list.rows.iter().map(of).collect()
    };
    let differs = |of: fn(&OptionRow) -> String| column(seen, of) != column(wanted, of);
    [
        ("count", seen.rows.len() != wanted.rows.len()),
        ("ranks", differs(|row| row.rank.to_string())),
        ("ids", differs(|row| row.id.clone())),
        ("verdicts", differs(|row| format!("{} {}", row.valid, row.verdict))),
        ("summary", !seen.summary.starts_with(&wanted.summary)),
        ("selected", seen.selected != wanted.selected || seen.selected_id != wanted.selected_id),
        ("geometry", seen.selected_angles != wanted.selected_angles),
        ("apply", seen.apply != wanted.apply),
    ]
    .into_iter()
    .filter_map(|(name, wrong)| wrong.then_some(name))
    .collect()
}

/// Drops, duplicates or changes a row while making the dependent fields consistent.
pub(super) fn expect_wrong_lists_are_found(
    ctx: &mut Ctx<'_>,
    seen: &OptionList,
    wanted: &OptionList,
    alternative: &OptionList,
) {
    type ListMutation = fn(&mut OptionList);
    let changes: [(&str, ListMutation); 3] = [
        ("count", |list| {
            list.rows.pop();
            "1 valid candidate, ".clone_into(&mut list.summary);
        }),
        ("ranks", |list| {
            if let Some(row) = list.rows.last_mut() {
                row.rank = 2;
            }
        }),
        ("verdicts", |list| {
            if let Some(row) = list.rows.last_mut() {
                row.valid = false;
                "Not valid".clone_into(&mut row.verdict);
            }
            "1 valid candidate, ".clone_into(&mut list.summary);
        }),
    ];
    for (fault, mutate) in changes {
        let mut candidate = seen.clone();
        mutate(&mut candidate);
        let found = list_faults(&candidate, wanted);
        ctx.expect(
            found.contains(&fault),
            "wrong-list-found",
            format!("a list with wrong {fault} passes: {found:?}"),
        );
    }
    let mut switched = seen.clone();
    switched.selected = alternative.selected;
    switched.selected_id.clone_from(&alternative.selected_id);
    switched.selected_angles.clone_from(&alternative.selected_angles);
    let found = list_faults(&switched, wanted);
    ctx.expect(
        found.contains(&"selected"),
        "wrong-selected-id-found",
        format!("a consistent switch passed: {found:?}"),
    );
    switched.selected = seen.selected;
    switched.selected_id.clone_from(&seen.selected_id);
    let found = list_faults(&switched, wanted);
    ctx.expect(
        found == ["geometry"],
        "wrong-selected-geometry-found",
        format!("the other option's angles under the selected ID were judged {found:?}"),
    );
}
