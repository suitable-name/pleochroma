use super::{
    amount_to_pos, atmosphere_label, celsius, format_amount, item_unit, share_units, total_max_ppma,
};
use pleochroma::optics::chromophore::{
    ColorRecipe, HostData,
    fermi::{Atmosphere, FermiData, FermiInput, FermiMode, FermiState, Growth, Verdict},
};

/// One element's column of the Fermi energy chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartColumn {
    /// Element symbol.
    pub element: String,
    /// Main species and its share ("Ni3+ 92 %").
    pub caption: String,
    /// A level of the element is only an estimate.
    pub estimated: bool,
}

/// One transition level of the Fermi energy chart.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartLevel {
    /// Index of the element's column.
    pub column: usize,
    /// Energy above the valence band in eV.
    pub ev: f64,
    /// The two species ("Ni3+/Ni2+").
    pub label: String,
    /// The level is only an estimate (drawn dashed).
    pub estimated: bool,
}

/// One finding of the crystal check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReasonView {
    /// One plain sentence.
    pub text: String,
    /// Where the limit comes from (the hover text).
    pub source: String,
    /// `0` passes, `1` at risk, `2` fails.
    pub verdict: usize,
}

/// The Growth Chemistry section: only for a host with a Fermi model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GrowthView {
    /// The recipe uses growth chemistry.
    pub on: bool,
    /// The Fermi level is fixed by the user.
    pub fixed: bool,
    /// Some level of the chart is only an estimate.
    pub has_estimated: bool,
    /// `0` melt, `1` flux.
    pub growth: usize,
    /// Index in [`Atmosphere::ALL`].
    pub atmosphere: usize,
    /// The host's band gap in eV (the chart's height and the slider's end).
    pub band_gap_ev: f64,
    /// The Fermi level in use, in eV above the valence band.
    pub fermi_ev: f64,
    /// "Fermi level 3.12 eV (the dopants alone: 3.80 eV)".
    pub readout: String,
    /// "Add Mg 45.2 ppm to reach it", or empty.
    pub reach: String,
    /// One column per element the recipe holds.
    pub columns: Vec<ChartColumn>,
    /// The levels of every column.
    pub levels: Vec<ChartLevel>,
    /// `0` passes, `1` at risk, `2` fails.
    pub verdict: usize,
    /// "Crystal: Passes".
    pub verdict_text: String,
    /// The reasons of the verdict, worst first.
    pub reasons: Vec<CheckReasonView>,
    /// "Total 120 ppma" (all items together), or empty.
    pub total_text: String,
    /// The total's position on its log slider.
    pub total_pos: f64,
}

/// The position of a verdict in the UI (`0` passes, `1` at risk, `2` fails).
const fn verdict_index(verdict: Verdict) -> usize {
    match verdict {
        Verdict::Pass => 0,
        Verdict::Risk => 1,
        Verdict::Fails => 2,
    }
}

/// "Fermi level 3.12 eV (...)": where it comes from, or how far it sits from the dopants' own.
fn readout_text(state: &FermiState, input: FermiInput) -> String {
    if matches!(input.mode, FermiMode::Fixed { .. }) {
        return format!(
            "Fermi level {:.2} eV (the dopants alone: {:.2} eV)",
            state.ef_ev, state.natural_ef_ev
        );
    }
    let cause = if state.annealed {
        "from the dopants after the anneal"
    } else {
        "from the dopants"
    };
    format!(
        "Fermi level {:.2} eV ({cause}, {} at {:.0} \u{b0}C)",
        state.ef_ev,
        atmosphere_label(state.atmosphere).to_lowercase(),
        celsius(state.temperature_k)
    )
}

/// The co-dopant amount that reaches a fixed Fermi level away from the dopants' own, in the
/// element's unit ("Add Mg 45.2 ppm to reach it"); empty when the level needs none.
fn reach_text(
    host: &HostData,
    data: &FermiData,
    recipe: &ColorRecipe,
    state: &FermiState,
) -> String {
    let fixed = recipe
        .fermi
        .is_some_and(|f| matches!(f.mode, FermiMode::Fixed { .. }));
    if !fixed || (state.ef_ev - state.natural_ef_ev).abs() <= data.check.ef_tolerance_ev {
        return String::new();
    }
    let Some(reach) = &state.reach else {
        return "No co-dopant amount reaches this level.".to_string();
    };
    let unit = item_unit(host, &reach.element);
    let held = recipe.amount(&reach.element);
    if reach.amount >= held {
        format!(
            "Add {} {} to reach it",
            reach.element,
            format_amount(reach.amount - held, &unit)
        )
    } else {
        format!(
            "Set {} to {} to reach it",
            reach.element,
            format_amount(reach.amount, &unit)
        )
    }
}

/// The chart columns and levels of a state: one column per element it holds, each level named by
/// its two species (the higher charge first, "Ni3+/Ni2+").
fn chart_of(data: &FermiData, state: &FermiState) -> (Vec<ChartColumn>, Vec<ChartLevel>) {
    let mut columns = Vec::new();
    let mut levels = Vec::new();
    for (column, el) in state.elements.iter().enumerate() {
        let tiers: &[String] = data
            .element(&el.element)
            .map_or(&[], |d| d.level_tiers.as_slice());
        for (i, ev) in el.levels_ev.iter().enumerate() {
            let (Some(lo), Some(hi)) = (el.shares.get(i), el.shares.get(i + 1)) else {
                continue;
            };
            levels.push(ChartLevel {
                column,
                ev: *ev,
                label: format!("{}/{}", hi.species, lo.species),
                estimated: tiers.get(i).map_or(el.estimated, |t| t == "estimated"),
            });
        }
        let caption = el.main_species().map_or_else(
            || el.element.clone(),
            |m| format!("{} {:.0} %", m.species, m.fraction * 100.0),
        );
        columns.push(ChartColumn {
            element: el.element.clone(),
            caption,
            estimated: el.estimated,
        });
    }
    (columns, levels)
}

/// The Growth Chemistry section of a recipe of a host with a Fermi model. One neutrality solve
/// (and, for a fixed level away from the dopants', one bisection) per call.
pub(super) fn growth_view(
    host: &HostData,
    data: &FermiData,
    recipe: &ColorRecipe,
    state: Option<&FermiState>,
) -> GrowthView {
    let mut g = GrowthView {
        band_gap_ev: data.band_gap_ev,
        ..GrowthView::default()
    };
    let Some(input) = recipe.fermi else {
        return g;
    };
    g.on = true;
    g.fixed = matches!(input.mode, FermiMode::Fixed { .. });
    g.growth = usize::from(input.growth == Growth::Flux);
    g.atmosphere = Atmosphere::ALL
        .iter()
        .position(|a| *a == input.atmosphere)
        .unwrap_or(1);
    let Some(state) = state else {
        return g;
    };
    g.fermi_ev = state.ef_ev;
    g.readout = readout_text(state, input);
    g.reach = reach_text(host, data, recipe, state);
    (g.columns, g.levels) = chart_of(data, state);
    g.has_estimated = g.levels.iter().any(|l| l.estimated);
    g.verdict = verdict_index(state.check.verdict);
    g.verdict_text = format!("Crystal: {}", state.check.verdict.label());
    g.reasons = state
        .check
        .reasons
        .iter()
        .map(|r| CheckReasonView {
            text: r.text.clone(),
            source: r.source.clone(),
            verdict: verdict_index(r.verdict),
        })
        .collect();
    let total: f64 = share_units(host, recipe).iter().map(|(_, u)| u).sum();
    if total > 0.0 {
        let ceiling = total_max_ppma(host, recipe);
        g.total_text = format!(
            "Total {} · limit {}",
            format_amount(total, "ppma_all"),
            format_amount(ceiling, "ppma_all")
        );
        g.total_pos = amount_to_pos(total, ceiling);
    }
    g
}
