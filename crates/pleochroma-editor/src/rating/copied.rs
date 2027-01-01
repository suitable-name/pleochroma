//! The line "Light: ..." of the text a figures card copies.
//!
//! Every front end that copies figures writes the line with these two functions.

use pleochroma::color::metrics::{ActiveEnergy, LightBudget};

/// The line of a light that splits into shares, in percent with one decimal.
///
/// It names Unresolved only where that share rounds to 0.1 or more.
#[must_use]
pub fn light_budget_line(budget: &LightBudget) -> String {
    let line = format!(
        "Light: Brilliance {} % \u{b7} Glare {} % \u{b7} Head shadow {} % \u{b7} Leak {} % \
         \u{b7} Dark sky {} %",
        tenth(budget.brilliance_pct),
        tenth(budget.glare_pct),
        tenth(budget.head_shadow_pct),
        tenth(budget.leak_pct),
        tenth(budget.dark_sky_pct),
    );
    with_unresolved(line, budget.unresolved_pct)
}

/// The line of a measured light without a budget: Brilliance, Glare and Brightness.
///
/// It names Unresolved as [`light_budget_line`] does.
#[must_use]
pub fn light_active_line(active: &ActiveEnergy) -> String {
    let line = format!(
        "Light: Brilliance {} % + Glare {} % = Brightness {} %",
        tenth(active.brilliance_pct),
        tenth(active.glare_pct),
        tenth(active.brightness_pct),
    );
    with_unresolved(line, active.unresolved_pct)
}

/// A share as the legend of the card writes it, without a negative zero.
fn tenth(share: f32) -> String {
    let share = if share > 0.0 { share } else { 0.0 };
    format!("{share:.1}")
}

fn with_unresolved(mut line: String, share: f32) -> String {
    let share = tenth(share);
    if share != "0.0" {
        line.push_str(" \u{b7} Unresolved ");
        line.push_str(&share);
        line.push_str(" %");
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn budget(unresolved_pct: f32) -> LightBudget {
        LightBudget {
            brilliance_pct: 40.04,
            glare_pct: 5.26,
            head_shadow_pct: 23.0,
            leak_pct: 30.0,
            dark_sky_pct: 0.0,
            unresolved_pct,
            samples: 1,
        }
    }

    const fn active(unresolved_pct: f32) -> ActiveEnergy {
        ActiveEnergy {
            brilliance_pct: 71.25,
            glare_pct: 4.0,
            brightness_pct: 75.25,
            head_shadow_pct: 12.0,
            unresolved_pct,
            samples: 1,
            unresolved_bounds_error: false,
        }
    }

    /// Fails when a form changes, a share is exchanged or left out, a zero Dark sky goes,
    /// or Unresolved is shown below the share that rounds to 0.1 or hidden at it.
    #[test]
    fn the_light_line_has_both_forms() {
        // 40.04 rounds down to 40.0 and 5.26 up to 5.3; a measured zero stays.
        const SHARES: &str = "Light: Brilliance 40.0 % \u{b7} Glare 5.3 % \u{b7} \
                              Head shadow 23.0 % \u{b7} Leak 30.0 % \u{b7} Dark sky 0.0 %";
        // 71.25 and 75.25 are exact in binary, so the tie goes to the even digit.
        const SUM: &str = "Light: Brilliance 71.2 % + Glare 4.0 % = Brightness 75.2 %";
        for (unresolved, ending) in [
            (0.0, ""),
            (0.04, ""),
            (-0.0, ""),
            (0.06, " \u{b7} Unresolved 0.1 %"),
            (2.0, " \u{b7} Unresolved 2.0 %"),
        ] {
            assert_eq!(
                light_budget_line(&budget(unresolved)),
                format!("{SHARES}{ending}")
            );
            assert_eq!(
                light_active_line(&active(unresolved)),
                format!("{SUM}{ending}")
            );
        }
    }
}
