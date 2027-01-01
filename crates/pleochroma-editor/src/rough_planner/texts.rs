//! The texts of a rough plan: the summary line and its notes, the model readout, the removed
//! volume and the weight check.

#[cfg(test)]
mod tests;

use glam::DVec3;
use pleochroma_cut_core::{
    rough_plan::{
        RoughMeasure,
        job::{JobRun, LockedOnly, SkippedDesigns},
        mesh_io::including_text,
    },
    yield_metrics::carat_weight,
};

use crate::words::upper_first;

/// What the model error says when the evaluation itself failed (a bug, not the model).
pub const INTERNAL_ERROR_TEXT: &str =
    "The model could not be evaluated (internal error); edit the model to retry.";

/// `n` with a comma between every group of three digits ("3,299").
#[must_use]
pub fn group_thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// The summary suffix naming designs left out because they are excluded from the planner
/// ("; 3 designs excluded from planning"), empty when there are none.
#[must_use]
pub fn excluded_note(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "; 1 design excluded from planning".to_string(),
        n => format!("; {} designs excluded from planning", group_thousands(n)),
    }
}

/// The summary suffix naming designs that could not be loaded or measured
/// ("; 3 designs could not be measured"), empty when there are none.
#[must_use]
pub fn unmeasured_note(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "; 1 design could not be measured".to_string(),
        n => format!("; {} designs could not be measured", group_thousands(n)),
    }
}

/// The summary suffix naming designs skipped for unresolvable concave tiers.
///
/// Concave tiers are curved-tool cuts ("; 2 designs skipped: concave tiers could not be
/// resolved"), empty when there are none. They are never planned as flat stones: that
/// would overstate their yield and carat. Nothing is saved for them, so the next run
/// tries again.
#[must_use]
pub fn concave_note(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "; 1 design skipped: its concave tiers could not be resolved".to_string(),
        n => format!(
            "; {} designs skipped: their concave tiers could not be resolved",
            group_thousands(n)
        ),
    }
}

/// The summary suffix naming designs whose file does not give the designed stone.
///
/// Such a file cannot be solved into a solid ("; 2 designs skipped: their design files could not
/// be solved"), empty when there are none. Nothing is saved for them.
#[must_use]
pub fn unresolved_note(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "; 1 design skipped: its design file could not be solved".to_string(),
        n => format!(
            "; {} designs skipped: their design files could not be solved",
            group_thousands(n)
        ),
    }
}

/// The summary suffix for designs with incomplete geometry reconstruction.
#[must_use]
pub fn incomplete_note(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "; reconstruction did not finish for 1 design".to_string(),
        n => format!(
            "; reconstruction did not finish for {} designs",
            group_thousands(n)
        ),
    }
}

/// The summary suffix for measurements the cache could not keep.
///
/// A failed cache write reads "; cache could not be saved (2 designs)", empty when every
/// measurement was saved. Those designs were still planned with, from memory; the next
/// run measures them again.
#[must_use]
pub fn cache_note(save_failures: usize) -> String {
    match save_failures {
        0 => String::new(),
        1 => "; cache could not be saved (1 design)".to_string(),
        n => format!(
            "; cache could not be saved ({} designs)",
            group_thousands(n)
        ),
    }
}

/// The summary suffix for designs that were planned as boxes only.
///
/// Such designs have no usable outline ("; 4 designs without an outline were only planned
/// as boxes"), empty when every design was fitted by its outline.
#[must_use]
pub fn outline_note(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "; 1 design without an outline was only planned as a box".to_string(),
        n => format!(
            "; {} designs without an outline were only planned as boxes",
            group_thousands(n)
        ),
    }
}

/// The summary line of a run, with the elapsed time passed in, in seconds.
#[must_use]
pub fn summary_text(layouts: usize, designs: usize, elapsed_secs: f64, note: &str) -> String {
    if layouts == 0 {
        return format!(
            "No layout fits: the rough is too small for the minimum girdle width, or no \
             measured design is small enough{note}."
        );
    }
    format!(
        "{layouts} layout{} from {} design{} -- {:.1} s{note}",
        if layouts == 1 { "" } else { "s" },
        group_thousands(designs),
        if designs == 1 { "" } else { "s" },
        elapsed_secs
    )
}

/// What the scan before a plan left out, or could not keep (the browser measures elsewhere and
/// has none).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanNotes {
    /// Designs whose file does not give the designed stone.
    pub unresolved: usize,
    /// Designs whose reconstruction did not finish.
    pub incomplete: usize,
    /// Measurements the cache could not keep.
    pub save_failures: usize,
}

/// The sentence tail that says what the plan left out or could not use.
///
/// It names the excluded designs, the designs left out or not usable, the concave designs
/// left unresolved, the files that do not solve, the incomplete reconstructions, the cache that
/// could not be written, and the designs planned as boxes only.
#[must_use]
pub fn plan_note(excluded: usize, skipped: &SkippedDesigns, scan: &ScanNotes) -> String {
    format!(
        "{}{}{}{}{}{}{}",
        excluded_note(excluded),
        unmeasured_note(skipped.unmeasured),
        concave_note(skipped.concave),
        unresolved_note(scan.unresolved),
        incomplete_note(scan.incomplete),
        cache_note(scan.save_failures),
        outline_note(skipped.no_outline)
    )
}

/// Why a search had no design to place, as the middle of a sentence.
fn no_usable_design(selected: usize) -> String {
    if selected == 1 {
        "the selected design has no usable design file".to_owned()
    } else {
        format!(
            "none of the {} selected designs has a usable design file",
            group_thousands(selected)
        )
    }
}

/// The sentence of a plan that holds only the locked stones, without its full stop.
#[must_use]
pub fn locked_only_text(why: LockedOnly, selected: usize, note: &str) -> String {
    match why {
        LockedOnly::SlotsUsed => {
            format!("The layout keeps the locked stones. They use every stone the limit allows{note}")
        }
        LockedOnly::DesignsUsed => format!(
            "The layout keeps the locked stones. Their designs use every design the limit allows, \
             and none of them is a candidate{note}"
        ),
        LockedOnly::NoUsableDesign => format!(
            "The layout keeps the locked stones: {}{note}",
            no_usable_design(selected)
        ),
        LockedOnly::NothingElseFits => {
            format!("The layout keeps the locked stones: no other stone fits beside them{note}")
        }
        LockedOnly::StoppedAtLimit => format!(
            "The layout keeps the locked stones: the time limit came before another stone was \
             found{note}"
        ),
    }
}

/// What a finished search says about itself.
#[derive(Debug, Clone, Copy)]
pub struct SearchFacts<'a> {
    /// The run the search answered with.
    pub run: &'a JobRun,
    /// How many designs were selected for it.
    pub selected: usize,
    /// The time the planning took, in seconds.
    pub elapsed_secs: f64,
    /// The tail of [`plan_note`].
    pub note: &'a str,
    /// The sentence of the time limit, when it stopped the search.
    pub stop_note: Option<&'a str>,
}

/// The summary line of a finished search, in whole sentences.
#[must_use]
pub fn search_summary(facts: &SearchFacts<'_>) -> String {
    let run = facts.run;
    let mut sentences = vec![outcome_sentence(facts)];
    if run.reduced {
        sentences.push("A second search reserved design slots for the locked stones.".to_owned());
    } else if run.layouts_omitted {
        sentences
            .push("Layouts exceeding the combined stone or design limit were omitted.".to_owned());
    }
    sentences.extend(facts.stop_note.map(str::to_owned));
    joined(&sentences)
}

/// The first sentence of [`search_summary`]: what the search came to.
fn outcome_sentence(facts: &SearchFacts<'_>) -> String {
    let run = facts.run;
    if let Some(why) = run.locked_only {
        return locked_only_text(why, facts.selected, facts.note);
    }
    if run.designs == 0 {
        return format!(
            "{}{}.",
            upper_first(&no_usable_design(facts.selected)),
            facts.note
        );
    }
    summary_text(
        run.layouts.len(),
        run.designs,
        facts.elapsed_secs,
        facts.note,
    )
}

/// A single sentence as it is; several each with one full stop, joined with a space.
fn joined(sentences: &[String]) -> String {
    if let [only] = sentences {
        return only.clone();
    }
    sentences
        .iter()
        .map(|sentence| format!("{}.", sentence.trim_end_matches('.')))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A volume in mm³ rounded to a whole number for display (negative or NaN shows as 0).
fn whole_mm3(volume_mm3: f64) -> usize {
    // The conversion saturates and maps a negative or NaN volume to 0.
    let whole = DVec3::splat(volume_mm3.round()).as_u64vec3().x;
    usize::try_from(whole).unwrap_or(usize::MAX)
}

/// The readout line for a measured rough: its volume (the gross volume when it has
/// inclusions, which it then says: "including 2 inclusions (128 mm³ with their margins)").
#[must_use]
pub fn model_text(measure: &RoughMeasure, specific_gravity: f64, material_name: &str) -> String {
    let volume_mm3 = measure.volume_mm3;
    let line = if material_name.is_empty() {
        format!("Model {} mm³", group_thousands(whole_mm3(volume_mm3)))
    } else {
        format_model_readout(volume_mm3, specific_gravity, material_name)
    };
    if measure.inclusion_count == 0 {
        line
    } else {
        format!(
            "{line} {}",
            including_text(measure.inclusion_count, measure.inclusion_mm3)
        )
    }
}

/// The "removes 84 mm³ (0.22 ct)" line of the selected cut.
#[must_use]
pub fn removed_text(removed_mm3: f64, specific_gravity: f64) -> String {
    format!(
        "removes {} mm³ ({:.2} ct)",
        group_thousands(whole_mm3(removed_mm3)),
        carat_weight(removed_mm3, specific_gravity)
    )
}

/// The weight check line and level to show.
///
/// It is the evaluation's, unless the weighed carat field holds something that is not a
/// positive number, which is reported instead (level 3). The model is evaluated either
/// way; only the check depends on the field.
#[must_use]
pub fn weight_check_lines(
    weighed_text: &str,
    check_text: String,
    check_level: i32,
) -> (String, i32) {
    match super::inputs::parse_weighed(weighed_text).map_err(String::from) {
        Err(message) => (message, 3),
        Ok(_) => (check_text, check_level),
    }
}

/// Live model volume and carat readout.
///
/// "Model 257 mm³ · 3.40 ct (Quartz, SG 2.65)" for 256.6 mm³ of quartz: 256.6 × 2.65 /
/// 200 = 3.40 ct.
#[must_use]
pub fn format_model_readout(volume_mm3: f64, specific_gravity: f64, material_name: &str) -> String {
    let ct = carat_weight(volume_mm3, specific_gravity);
    // A model volume is non-negative and far below usize::MAX; the cast saturates anyway.
    let vol_int = pleochroma::cast::f64_to_usize(volume_mm3.round());
    let formatted_vol = group_thousands(vol_int);
    format!("Model {formatted_vol} mm³ · {ct:.2} ct ({material_name}, SG {specific_gravity:.2})")
}

/// Live weight check feedback against weighed rough.
///
/// Returns `(text, level)` where level is:
/// - 0: none (no weight entered, or no material picked so the model has no weight yet)
/// - 1: matches (within ±5 %, inclusive)
/// - 2: close (within ±15 %, inclusive)
/// - 3: check the model (beyond that)
///
/// The bands are applied to the percentage as shown, rounded to one decimal, so a model
/// that is exactly 5 % off in decimal terms ("0.735 ct against 0.7 ct") matches whatever
/// the last bit of the binary division says.
#[must_use]
pub fn format_weight_check(
    volume_mm3: f64,
    specific_gravity: f64,
    weighed_ct: Option<f64>,
) -> (String, i32) {
    let Some(weighed) = weighed_ct.filter(|&w| w > 0.0) else {
        return (String::new(), 0);
    };
    if !specific_gravity.is_finite() || specific_gravity <= 0.0 {
        return (String::new(), 0);
    }

    let model_ct = carat_weight(volume_mm3, specific_gravity);
    let diff_pct = ((model_ct - weighed) / weighed) * 100.0;
    let shown_pct = (diff_pct * 10.0).round() / 10.0;
    let abs_diff_pct = shown_pct.abs();
    let sign = if shown_pct < 0.0 { "-" } else { "+" };

    if abs_diff_pct <= 5.0 {
        (
            format!("matches weighed {weighed:.2} ct ({sign}{abs_diff_pct:.1} %)"),
            1,
        )
    } else if abs_diff_pct <= 15.0 {
        (format!("close to weighed ({sign}{abs_diff_pct:.1} %)"), 2)
    } else if shown_pct > 0.0 {
        (
            format!("check the model: {abs_diff_pct:.0} % heavier than weighed"),
            3,
        )
    } else {
        (
            format!("check the model: {abs_diff_pct:.0} % lighter than weighed"),
            3,
        )
    }
}
