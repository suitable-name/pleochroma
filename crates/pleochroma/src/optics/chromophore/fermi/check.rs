//! The crystal check: whether a doped crystal at its Fermi level grows cleanly.
//!
//! Every rule reads its limits from the data ([`CheckLimits`](super::CheckLimits) and the
//! element blocks). Only the rules with a source say "Fails" (solubility, native compensation,
//! an unreachable Fermi level); the others say "Risk".

use super::{
    Atmosphere, FermiData, Growth,
    solve::{ElementState, Reach},
};

/// How a crystal fares, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Verdict {
    /// Nothing known stands against it.
    #[default]
    Pass,
    /// It may grow with flaws, or the prediction is less sure.
    Risk,
    /// It does not grow as a clean single crystal.
    Fails,
}

impl Verdict {
    /// The word the UI and the CLI show.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pass => "Passes",
            Self::Risk => "At Risk",
            Self::Fails => "Fails",
        }
    }
}

/// One finding of the check.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckReason {
    /// Rule id (`"C1"` ... `"C9"`, plan section 5).
    pub rule: &'static str,
    /// What the finding means for the crystal.
    pub verdict: Verdict,
    /// The element the finding is about, if any.
    pub element: Option<String>,
    /// One plain sentence for the user.
    pub text: String,
    /// Where the limit comes from.
    pub source: String,
}

/// The verdict and its reasons, worst first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CrystalCheck {
    /// The worst verdict of the reasons (`Pass` without reasons).
    pub verdict: Verdict,
    /// The findings, worst first.
    pub reasons: Vec<CheckReason>,
}

/// What the check looks at.
pub(super) struct CheckInput<'a> {
    pub temperature_k: f64,
    pub atmosphere: Atmosphere,
    pub growth: Growth,
    pub ef: f64,
    pub natural_ef: f64,
    pub fixed: bool,
    pub reach: Option<&'a Reach>,
    pub elements: &'a [ElementState],
    pub vacancies_ppma: f64,
}

/// Solubility in ppma at `t` (K) from `[T, ppma]` points: linear in `ln` against `1/T`,
/// extrapolated from the two nearest points (one point: that value).
fn solubility_at(points: &[[f64; 2]], t: f64) -> Option<f64> {
    let mut pts: Vec<[f64; 2]> = points.to_vec();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    match pts.as_slice() {
        [] => None,
        [only] => Some(only[1]),
        _ => {
            let i = pts
                .windows(2)
                .position(|w| t <= w[1][0])
                .unwrap_or(pts.len() - 2);
            let ([t0, s0], [t1, s1]) = (pts[i], pts[i + 1]);
            let (x0, x1, x) = (1.0 / t0, 1.0 / t1, 1.0 / t);
            let slope = (s1.ln() - s0.ln()) / (x1 - x0);
            Some(slope.mul_add(x - x0, s0.ln()).exp())
        }
    }
}

fn celsius(t: f64) -> f64 {
    (t - 273.15).round()
}

fn reason(
    rule: &'static str,
    verdict: Verdict,
    element: Option<&str>,
    text: String,
    source: &str,
) -> CheckReason {
    CheckReason {
        rule,
        verdict,
        element: element.map(str::to_string),
        text,
        source: source.to_string(),
    }
}

/// The rules about one element (C1, C4 to C7, C9).
fn element_reasons(
    fermi: &FermiData,
    input: &CheckInput<'_>,
    st: &ElementState,
) -> Vec<CheckReason> {
    let lim = &fermi.check;
    let mut out = Vec::new();
    let Some(e) = fermi.element(&st.element) else {
        return out;
    };
    let el = st.element.as_str();
    if let Some(sol) = solubility_at(&e.solubility, input.temperature_k)
        && st.ppma > sol
    {
        let phase = e.second_phase.as_deref().unwrap_or("a second phase");
        out.push(reason(
            "C1",
            Verdict::Fails,
            Some(el),
            format!(
                "{el}: {:.0} ppma is more than the crystal holds at {:.0} °C (about {sol:.0} ppma); {phase} forms.",
                st.ppma,
                celsius(input.temperature_k)
            ),
            &e.solubility_source,
        ));
    }
    if e.risks.iter().any(|r| r == "metal_reduction")
        && (input.atmosphere == Atmosphere::Reducing || input.ef > lim.metal_reduction_ef_ev)
    {
        out.push(reason(
            "C4",
            Verdict::Risk,
            Some(el),
            format!("{el} may come out as metal particles under these reducing conditions."),
            &lim.source,
        ));
    }
    if e.risks.iter().any(|r| r == "volatile") && input.growth == Growth::Melt {
        out.push(reason(
            "C5",
            Verdict::Risk,
            Some(el),
            format!("{el} evaporates from the melt: the crystal holds less than the charge."),
            &lim.source,
        ));
    }
    if e.solubility.is_empty()
        && st.ppma > lim.radius_min_ppma
        && let Some(r) = e.radius_angstrom
    {
        let mismatch = (r - lim.host_radius_angstrom).abs() / lim.host_radius_angstrom;
        if mismatch > lim.radius_mismatch {
            out.push(reason(
                "C6",
                Verdict::Risk,
                Some(el),
                format!(
                    "{el} is {:.0} % larger or smaller than the aluminium it replaces; little of it enters the crystal.",
                    mismatch * 100.0
                ),
                &lim.source,
            ));
        }
    }
    if let (Some(limit), Some(note)) = (e.risk_ppma, e.risk_note.as_deref())
        && st.ppma > limit
    {
        out.push(reason(
            "C7",
            Verdict::Risk,
            Some(el),
            format!("{el} above {limit:.0} ppma: {note}"),
            &e.solubility_source,
        ));
    }
    if st.estimated {
        out.push(reason(
            "C9",
            Verdict::Risk,
            Some(el),
            format!("{el}: its charge states are estimated from the trend of the 3d metals."),
            &e.level_source,
        ));
    }
    out
}

/// The rules about the whole crystal (C2, C3, C8).
fn crystal_reasons(fermi: &FermiData, input: &CheckInput<'_>) -> Vec<CheckReason> {
    let lim = &fermi.check;
    let mut out = Vec::new();
    if input.vacancies_ppma > lim.vacancy_fail_ppma {
        out.push(reason(
            "C2",
            Verdict::Fails,
            None,
            format!(
                "The crystal needs about {:.0} ppma of vacancies to balance its dopants: it grows cloudy and cracks.",
                input.vacancies_ppma
            ),
            &lim.source,
        ));
    } else if input.vacancies_ppma > lim.vacancy_risk_ppma {
        out.push(reason(
            "C2",
            Verdict::Risk,
            None,
            format!(
                "About {:.0} ppma of vacancies balance the dopants; the crystal may grow cloudy.",
                input.vacancies_ppma
            ),
            &lim.source,
        ));
    }
    if input.fixed
        && (input.ef - input.natural_ef).abs() > lim.ef_tolerance_ev
        && input.reach.is_none()
    {
        out.push(reason(
            "C3",
            Verdict::Fails,
            None,
            format!(
                "No co-dopant amount moves the Fermi level from {:.2} to {:.2} eV in this atmosphere.",
                input.natural_ef, input.ef
            ),
            &lim.source,
        ));
    }
    let total: f64 = input.elements.iter().map(|st| st.ppma).sum();
    if total > lim.total_dopant_risk_ppma {
        out.push(reason(
            "C8",
            Verdict::Risk,
            None,
            format!(
                "{total:.0} ppma of dopants in all: the color prediction is less reliable at this level."
            ),
            &lim.source,
        ));
    }
    out
}

/// Runs every rule; the reasons come worst first, then by rule id.
pub(super) fn check(fermi: &FermiData, input: &CheckInput<'_>) -> CrystalCheck {
    let mut reasons: Vec<CheckReason> = input
        .elements
        .iter()
        .flat_map(|st| element_reasons(fermi, input, st))
        .chain(crystal_reasons(fermi, input))
        .collect();
    reasons.sort_by(|a, b| b.verdict.cmp(&a.verdict).then(a.rule.cmp(b.rule)));
    CrystalCheck {
        verdict: reasons.iter().map(|r| r.verdict).max().unwrap_or_default(),
        reasons,
    }
}
