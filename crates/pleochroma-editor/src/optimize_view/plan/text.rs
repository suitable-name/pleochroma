//! The words of the duration estimate under the Optimize button.

/// A duration in plain words: "about 40 seconds", "about 3 minutes".
#[must_use]
pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "unknown".to_string();
    }
    if seconds < 2.0 {
        "a second or two".to_string()
    } else if seconds < 60.0 {
        let rounded = if seconds < 10.0 {
            seconds.round()
        } else {
            (seconds / 5.0).round() * 5.0
        };
        format!("about {rounded:.0} seconds")
    } else if seconds < 5400.0 {
        let minutes = (seconds / 60.0).round();
        if minutes < 1.5 {
            "about 1 minute".to_string()
        } else {
            format!("about {minutes:.0} minutes")
        }
    } else {
        format!("about {:.1} hours", seconds / 3600.0)
    }
}

/// The line under the Optimize button: the estimate, and whether it comes from a measured
/// rate or from the design size alone.
#[must_use]
pub fn estimate_text(seconds: f64, measured: bool) -> String {
    let duration = format_duration(seconds);
    if measured {
        format!("Estimated time: {duration} (from your last run on this design).")
    } else {
        format!(
            "Estimated time: {duration} (a rough guess from the design size; the next run is estimated from this one)."
        )
    }
}

/// [`estimate_text`] for a run with a pattern term: it also says that each try rocks the stone.
#[must_use]
pub fn estimate_pattern_text(seconds: f64, measured: bool) -> String {
    let duration = format_duration(seconds);
    if measured {
        format!(
            "Estimated time: {duration} (from your last run on this design; each try also rocks the stone)."
        )
    } else {
        format!("Estimated time: {duration} (each try also rocks the stone).")
    }
}
