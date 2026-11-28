//! `sapphire`: the growth chemistry of a lab-grown sapphire.
//!
//! The dopants (in ppma of all atoms, whatever unit the recipe keeps each element in), the growth
//! atmosphere and method and the anneals go into a corundum color recipe with growth chemistry.
//! The command prints the Fermi level, the charge state of every dopant, the native vacancies,
//! the crystal check and the color at a path, from the same functions the Material Editor uses.

use super::{key_values, list_block};
use crate::{
    args::{Anneal, SapphireArgs},
    format::{json_number, json_text},
    outcome::{CliError, CommandResult, Outcome},
};
use pleochroma::{
    color::body_color::{Illuminant, body_colors},
    optics::{
        absorption::AbsorptionTensor,
        chromophore::{
            ChromophoreCatalogue, ColorRecipe, FermiInput, FermiMode, Growth, HostData,
            ResolveWarning,
            fermi::{self, ElementState, FermiState, SpeciesShare, Verdict},
            resolve,
        },
    },
};
use serde_json::{Value, json};
use std::fmt::Write as _;

/// The host the command works on.
const HOST_ID: &str = "corundum";

/// Illuminant A, the incandescent standard, in kelvin.
const ILLUMINANT_A_K: f32 = 2856.0;

/// Kelvin at 0 degrees Celsius.
const ZERO_CELSIUS_K: f64 = 273.15;

/// The smallest share of a charge state the text names, as a fraction.
const MIN_SHARE: f64 = 0.005;

// --- The recipe ----------------------------------------------------------------------------

/// The number density in cm^-3 of one unit of the input unit of `element`.
fn unit_density(host: &HostData, element: &str) -> Result<f64, CliError> {
    let unit = host
        .element_unit(element)
        .ok_or_else(|| CliError::design(format!("{element} has no amount unit in sapphire")))?;
    let density = host.n_site_for_unit(&unit);
    if density.is_finite() && density > 0.0 {
        Ok(density)
    } else {
        Err(CliError::design(format!(
            "{element} has no usable amount unit in sapphire ({unit})"
        )))
    }
}

/// `ppma` of all atoms as the amount in the input unit of `element`.
fn amount_of_ppma(host: &HostData, element: &str, ppma: f64) -> Result<f64, CliError> {
    Ok(ppma * 1e-6 * host.total_atom_density_cm3 / unit_density(host, element)?)
}

/// An amount in the input unit of `element` as ppma of all atoms.
fn ppma_of_amount(host: &HostData, element: &str, amount: f64) -> Option<f64> {
    let density = unit_density(host, element).ok()?;
    Some(amount * density / (1e-6 * host.total_atom_density_cm3))
}

/// The corundum recipe `args` describe.
fn build_recipe(
    catalogue: &ChromophoreCatalogue,
    host: &HostData,
    args: &SapphireArgs,
) -> Result<ColorRecipe, CliError> {
    let selectable = catalogue.selectable_elements(HOST_ID);
    let mut recipe = ColorRecipe::new(HOST_ID, catalogue.data_version);
    for (element, ppma) in &args.dopants {
        if !selectable.contains(element) {
            return Err(CliError::usage(format!(
                "unknown dopant {element:?} for sapphire. Available: {}",
                selectable.join(", ")
            )));
        }
        recipe.set_amount(element, amount_of_ppma(host, element, *ppma)?);
    }
    recipe.treatments = args
        .anneals
        .iter()
        .map(|anneal| anneal.treatment_id().to_string())
        .collect();
    recipe.reference_path_mm = args.path_mm;
    recipe.fermi = Some(FermiInput {
        mode: args
            .fermi_ev
            .map_or(FermiMode::FromDopants, |ef_ev| FermiMode::Fixed { ef_ev }),
        atmosphere: args.atmosphere,
        growth: args.growth,
    });
    Ok(recipe)
}

// --- The color -----------------------------------------------------------------------------

/// A color under one illuminant.
struct Shade {
    /// CIE L*a*b*.
    lab: [f64; 3],
    /// `#rrggbb`.
    hex: String,
    /// Whether the color lies outside the sRGB gamut and was clipped.
    clipped: bool,
}

/// The unpolarised color of `tensor` at `path_mm` under `illuminant`.
fn shade(tensor: &AbsorptionTensor, path_mm: f64, illuminant: Illuminant) -> Shade {
    let color = body_colors(tensor, path_mm, illuminant).unpolarised;
    Shade {
        lab: color.lab,
        hex: format!(
            "#{:02x}{:02x}{:02x}",
            color.srgb[0], color.srgb[1], color.srgb[2]
        ),
        clipped: color.out_of_gamut,
    }
}

/// The text of one color line: `L* 72.1  a* 12.3  b* -4.5  #aabbcc`.
fn shade_text(shade: &Shade) -> String {
    let clipped = if shade.clipped {
        " (outside sRGB, clipped)"
    } else {
        ""
    };
    format!(
        "L* {:.1}  a* {:.1}  b* {:.1}  {}{clipped}",
        shade.lab[0], shade.lab[1], shade.lab[2], shade.hex
    )
}

/// One color as JSON.
fn shade_json(shade: &Shade) -> Value {
    json!({
        "lab": shade.lab.map(|v| json_number(v, 2)),
        "srgb": shade.hex,
        "out_of_gamut": shade.clipped,
    })
}

// --- The words -----------------------------------------------------------------------------

/// The word for a growth method.
const fn growth_word(growth: Growth) -> &'static str {
    match growth {
        Growth::Melt => "melt",
        Growth::Flux => "flux",
    }
}

/// The word for a verdict, as the key of the JSON.
const fn verdict_id(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Pass => "pass",
        Verdict::Risk => "risk",
        Verdict::Fails => "fails",
    }
}

/// The atmosphere of `state` as words: `strongly oxidizing`.
fn atmosphere_words(state: &FermiState) -> String {
    state.atmosphere.id().replace('_', " ")
}

/// An amount in ppma with the digits it needs.
fn ppma_text(ppma: f64) -> String {
    if ppma >= 10.0 {
        format!("{ppma:.1}")
    } else {
        format!("{ppma:.2}")
    }
}

/// Degrees Celsius of a temperature in kelvin.
const fn celsius(kelvin: f64) -> f64 {
    kelvin - ZERO_CELSIUS_K
}

/// The charge states of an element above the smallest share, largest first.
fn main_shares(element: &ElementState) -> Vec<&SpeciesShare> {
    let mut shares: Vec<&SpeciesShare> = element
        .shares
        .iter()
        .filter(|share| share.fraction >= MIN_SHARE)
        .collect();
    shares.sort_by(|a, b| b.fraction.total_cmp(&a.fraction));
    shares
}

/// Notes on what the model changed: amounts above the most it holds, anneals it could not use.
fn notes(host: &HostData, warnings: &[ResolveWarning]) -> Vec<String> {
    warnings
        .iter()
        .filter_map(|warning| match warning {
            ResolveWarning::AmountClamped {
                id,
                requested,
                used,
            } => {
                let ppma = |amount: f64| ppma_of_amount(host, id, amount).unwrap_or(amount);
                Some(format!(
                    "{id}: {} ppma asked for, {} ppma used (the most the model holds)",
                    ppma_text(ppma(*requested)),
                    ppma_text(ppma(*used))
                ))
            }
            ResolveWarning::TreatmentSkipped { id, reason } => {
                Some(format!("anneal {id} not applied: {reason}"))
            }
            _ => None,
        })
        .collect()
}

// --- The report ----------------------------------------------------------------------------

/// Everything the report prints.
struct Report {
    /// The growth chemistry of the recipe.
    state: FermiState,
    /// The color under daylight (D65).
    d65: Shade,
    /// The color under illuminant A.
    a: Shade,
    /// What the model changed.
    notes: Vec<String>,
}

/// The conditions and Fermi level lines.
fn conditions(args: &SapphireArgs, state: &FermiState) -> Vec<(&'static str, String)> {
    let annealed = if args.anneals.is_empty() {
        "no".to_string()
    } else {
        format!(
            "yes ({})",
            args.anneals
                .iter()
                .copied()
                .map(Anneal::word)
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let set_by = if state.annealed {
        ", set by the anneal"
    } else {
        ""
    };
    let level = if args.fermi_ev.is_some() {
        format!(
            "{:.2} eV above the valence band (fixed by you)",
            state.ef_ev
        )
    } else {
        format!(
            "{:.2} eV above the valence band (from the dopants)",
            state.ef_ev
        )
    };
    vec![
        ("Growth", growth_word(args.growth).to_string()),
        ("Atmosphere", format!("{}{set_by}", atmosphere_words(state))),
        (
            "Freeze-in",
            format!("{:.0} \u{b0}C", celsius(state.temperature_k)),
        ),
        ("Annealed", annealed),
        ("Fermi level", level),
        (
            "Dopants' own",
            format!("{:.2} eV above the valence band", state.natural_ef_ev),
        ),
    ]
}

/// The charge state lines of every dopant.
fn charge_lines(state: &FermiState) -> Vec<String> {
    state
        .elements
        .iter()
        .map(|element| {
            let shares = main_shares(element)
                .iter()
                .map(|share| format!("{} {:.1} %", share.species, share.fraction * 100.0))
                .collect::<Vec<_>>()
                .join(", ");
            let estimated = if element.estimated {
                " (levels estimated)"
            } else {
                ""
            };
            format!(
                "{:<2} {:>7} ppma: {shares}{estimated}",
                element.element,
                ppma_text(element.ppma)
            )
        })
        .collect()
}

/// The native vacancy line.
fn vacancy_line(state: &FermiState) -> String {
    let parts: Vec<String> = state
        .natives
        .iter()
        .map(|native| format!("{} {} ppma", native.name, ppma_text(native.ppma)))
        .collect();
    let detail = if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join(", "))
    };
    format!("{} ppma in all{detail}", ppma_text(state.vacancies_ppma))
}

/// The text report.
fn text_report(args: &SapphireArgs, report: &Report) -> String {
    let state = &report.state;
    let mut text = String::from("Sapphire growth chemistry\n\nConditions\n");
    for line in key_values(&conditions(args, state)).lines() {
        let _ = writeln!(text, "  {line}");
    }
    text.push('\n');
    text.push_str(&list_block("Charge states", &charge_lines(state)));
    let _ = writeln!(text, "\nNative vacancies: {}", vacancy_line(state));
    if let Some(reach) = &state.reach {
        let _ = writeln!(
            text,
            "{} {} ppma brings the Fermi level to {:.2} eV",
            reach.element,
            ppma_text(reach.ppma),
            state.ef_ev
        );
    }
    let _ = writeln!(text, "\nCrystal check: {}", state.check.verdict.label());
    for reason in &state.check.reasons {
        let _ = writeln!(text, "  {}  {}", reason.rule, reason.text);
    }
    let _ = writeln!(text, "\nColor (unpolarised, {:.1} mm path)", args.path_mm);
    let _ = writeln!(text, "  D65:  {}", shade_text(&report.d65));
    let _ = writeln!(text, "  A:    {}", shade_text(&report.a));
    let notes = list_block("Notes", &report.notes);
    if !notes.is_empty() {
        text.push('\n');
        text.push_str(&notes);
    }
    text
}

/// One element's charge states as JSON.
fn element_json(element: &ElementState) -> Value {
    json!({
        "element": element.element,
        "ppma": json_number(element.ppma, 4),
        "species": element
            .shares
            .iter()
            .map(|share| json!({
                "species": share.species,
                "fraction": json_number(share.fraction, 4),
            }))
            .collect::<Vec<_>>(),
        "levels_ev": element.levels_ev.iter().map(|v| json_number(*v, 3)).collect::<Vec<_>>(),
        "levels_estimated": element.estimated,
    })
}

/// The JSON report.
fn json_report(args: &SapphireArgs, report: &Report) -> String {
    let state = &report.state;
    json_text(&json!({
        "conditions": {
            "growth": growth_word(args.growth),
            "atmosphere": state.atmosphere.id(),
            "freeze_in_k": json_number(state.temperature_k, 2),
            "freeze_in_c": json_number(celsius(state.temperature_k), 2),
            "annealed": state.annealed,
            "anneals": args.anneals.iter().copied().map(Anneal::word).collect::<Vec<_>>(),
        },
        "fermi": {
            "used_ev": json_number(state.ef_ev, 4),
            "dopants_own_ev": json_number(state.natural_ef_ev, 4),
            "fixed": args.fermi_ev.is_some(),
        },
        "elements": state.elements.iter().map(element_json).collect::<Vec<_>>(),
        "natives": state
            .natives
            .iter()
            .map(|native| json!({
                "id": native.id,
                "name": native.name,
                "ppma": json_number(native.ppma, 4),
            }))
            .collect::<Vec<_>>(),
        "vacancies_ppma": json_number(state.vacancies_ppma, 4),
        "reach": state.reach.as_ref().map(|reach| json!({
            "element": reach.element,
            "ppma": json_number(reach.ppma, 4),
            "amount": json_number(reach.amount, 6),
            "fermi_ev": json_number(state.ef_ev, 4),
        })),
        "check": {
            "verdict": verdict_id(state.check.verdict),
            "label": state.check.verdict.label(),
            "reasons": state
                .check
                .reasons
                .iter()
                .map(|reason| json!({
                    "rule": reason.rule,
                    "verdict": verdict_id(reason.verdict),
                    "element": reason.element,
                    "text": reason.text,
                    "source": reason.source,
                }))
                .collect::<Vec<_>>(),
        },
        "color": {
            "polarisation": "unpolarised",
            "path_mm": json_number(f64::from(args.path_mm), 3),
            "d65": shade_json(&report.d65),
            "a": shade_json(&report.a),
        },
        "notes": report.notes,
    }))
}

/// Runs `sapphire`.
///
/// # Errors
///
/// [`CliError`] when a dopant is not offered for sapphire, the Fermi level lies outside the band
/// gap, or the catalogue has no growth chemistry for corundum.
pub fn run(args: &SapphireArgs) -> CommandResult {
    let catalogue = ChromophoreCatalogue::global();
    let host = catalogue
        .host(HOST_ID)
        .ok_or_else(|| CliError::design("the chromophore catalogue has no corundum host"))?;
    let gap = host
        .fermi
        .as_ref()
        .ok_or_else(|| CliError::design("the corundum host has no growth chemistry"))?
        .band_gap_ev;
    if let Some(ef) = args.fermi_ev
        && ef > gap
    {
        return Err(CliError::usage(format!(
            "--fermi needs eV from 0 to the band gap ({gap}), got {ef}"
        )));
    }
    let recipe = build_recipe(catalogue, host, args)?;
    let state = fermi::recipe_state(catalogue, &recipe)
        .ok_or_else(|| CliError::design("the recipe has no growth chemistry"))?;
    let (tensor, warnings) =
        resolve(&recipe, catalogue).map_err(|error| CliError::design(error.to_string()))?;
    let path_mm = f64::from(recipe.reference_path_mm);
    let report = Report {
        state,
        d65: shade(&tensor, path_mm, Illuminant::D65),
        a: shade(&tensor, path_mm, Illuminant::Planckian(ILLUMINANT_A_K)),
        notes: notes(host, &warnings),
    };
    let text = if args.json {
        json_report(args, &report)
    } else {
        text_report(args, &report)
    };
    Ok(Outcome::text(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Command, parse};

    /// The anneals `--anneal` takes.
    const ANNEALS: [Anneal; 3] = [Anneal::Reducing, Anneal::Oxidizing, Anneal::Beryllium];

    fn args(line: &str) -> SapphireArgs {
        let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        match parse(&words) {
            Ok(Command::Sapphire(args)) => args,
            other => panic!("{line:?} should parse as sapphire, got {other:?}"),
        }
    }

    #[test]
    fn ppma_and_the_input_unit_convert_both_ways() {
        let catalogue = ChromophoreCatalogue::global();
        let host = catalogue.host(HOST_ID).expect("corundum");
        for element in ["Cr", "Mg", "Ni", "Ti"] {
            let amount = amount_of_ppma(host, element, 12.5).expect("an amount");
            let back = ppma_of_amount(host, element, amount).expect("ppma");
            assert!((back - 12.5).abs() < 1e-9, "{element}: {back}");
        }
    }

    #[test]
    fn every_anneal_names_a_corundum_treatment() {
        let catalogue = ChromophoreCatalogue::global();
        let host = catalogue.host(HOST_ID).expect("corundum");
        for anneal in ANNEALS {
            assert!(
                host.treatments
                    .iter()
                    .any(|treatment| treatment.id == anneal.treatment_id()),
                "{anneal:?}"
            );
        }
    }

    #[test]
    fn an_unknown_element_is_refused_with_the_list() {
        let error = run(&args("sapphire --dopant Xx=5")).expect_err("not a dopant");
        assert!(
            error.message.contains("unknown dopant"),
            "{}",
            error.message
        );
        assert!(error.message.contains("Cr"), "{}", error.message);
    }

    #[test]
    fn a_fermi_level_above_the_gap_is_refused() {
        let error = run(&args("sapphire --dopant Cr=5 --fermi 9.5")).expect_err("above the gap");
        assert!(error.message.contains("band gap"), "{}", error.message);
    }

    #[test]
    fn the_text_report_has_every_section() {
        let outcome = run(&args(
            "sapphire --dopant Ni=20 --dopant Cr=20 --atmosphere oxidizing",
        ))
        .expect("a report");
        for part in [
            "Conditions",
            "Fermi level:",
            "Charge states",
            "Native vacancies:",
            "Crystal check:",
            "D65:",
            "A:",
        ] {
            assert!(outcome.stdout.contains(part), "{part}: {}", outcome.stdout);
        }
    }

    #[test]
    fn the_json_report_has_the_same_data() {
        let outcome = run(&args(
            "sapphire --dopant Mg=10 --dopant Cr=5 --fermi 3.3 --json",
        ))
        .expect("a report");
        let value: Value = serde_json::from_str(&outcome.stdout).expect("JSON");
        assert_eq!(value["fermi"]["fixed"], json!(true));
        assert!(value["color"]["d65"]["srgb"].is_string());
        assert!(value["check"]["reasons"].is_array());
        assert!(value["elements"].as_array().is_some_and(|e| !e.is_empty()));
    }
}
