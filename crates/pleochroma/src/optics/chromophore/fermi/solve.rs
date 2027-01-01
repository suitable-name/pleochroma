//! Charge neutrality: the Fermi level, the charge states and the native defects of a recipe.

use std::collections::BTreeMap;

use super::{
    Atmosphere, FermiData, FermiElementData, FermiInput, FermiMode, Growth, K_B_EV,
    NativeDefectData,
    check::{self, CheckInput, CrystalCheck},
};
use crate::optics::chromophore::HostData;

/// Element -> species -> fraction, the type of
/// [`HostData::treated_split`](crate::optics::chromophore::HostData::treated_split).
pub type Split = BTreeMap<String, BTreeMap<String, f64>>;

/// One species of an element and its share.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeciesShare {
    /// Species label (`"Ni3+"`).
    pub species: String,
    /// Fraction of the element in this species (the shares of an element add up to 1).
    pub fraction: f64,
}

/// The charge states of one element at the Fermi level.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementState {
    /// Element symbol.
    pub element: String,
    /// Amount in ppma of all atoms.
    pub ppma: f64,
    /// Every species of the element with its share, in the data's order (lowest charge first).
    pub shares: Vec<SpeciesShare>,
    /// Transition levels of the element in eV above the VBM (between neighbouring species).
    pub levels_ev: Vec<f64>,
    /// Whether a level of the element is only an estimate.
    pub estimated: bool,
}

impl ElementState {
    /// The species with the largest share.
    #[must_use]
    pub fn main_species(&self) -> Option<&SpeciesShare> {
        self.shares
            .iter()
            .max_by(|a, b| a.fraction.total_cmp(&b.fraction))
    }
}

/// A native defect's amount at the Fermi level.
#[derive(Debug, Clone, PartialEq)]
pub struct DefectState {
    /// Defect id (`"V_O"`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Amount of all its charge states in ppma of all atoms.
    pub ppma: f64,
}

/// The co-dopant amount that brings the Fermi level to a fixed value.
#[derive(Debug, Clone, PartialEq)]
pub struct Reach {
    /// Co-dopant element.
    pub element: String,
    /// Its total amount in ppma (what the recipe holds plus what is added).
    pub ppma: f64,
    /// The same total in the element's input unit.
    pub amount: f64,
}

/// A co-dopant that moves a recipe's Fermi level towards a wanted one: the answer of
/// [`co_dopant_towards`].
#[derive(Debug, Clone, PartialEq)]
pub struct CoDopantMove {
    /// The Fermi level the amounts give by themselves, eV above the VBM.
    pub natural_ef_ev: f64,
    /// The co-dopant with its total amount. `None` when the wanted level is the amounts' own
    /// (within the tolerance of the crystal check), or no co-dopant that may be added moves the
    /// level that way.
    pub co_dopant: Option<Reach>,
    /// The Fermi level with that co-dopant: the wanted one, or as near to it as the co-dopant's
    /// bound brings it. Without a co-dopant it is the natural one.
    pub ef_ev: f64,
}

/// The result of [`solve`].
#[derive(Debug, Clone, PartialEq)]
pub struct FermiState {
    /// The Fermi level used for the charge states, eV above the VBM.
    pub ef_ev: f64,
    /// The Fermi level the dopants, atmosphere and temperature give by themselves.
    pub natural_ef_ev: f64,
    /// Freeze-in temperature in K.
    pub temperature_k: f64,
    /// Atmosphere in effect (growth, or the last anneal).
    pub atmosphere: Atmosphere,
    /// Whether an anneal treatment set the conditions.
    pub annealed: bool,
    /// Oxygen chemical potential in eV.
    pub mu_o_ev: f64,
    /// Charge states of every element the recipe holds (amount above 0).
    pub elements: Vec<ElementState>,
    /// Native defects at the Fermi level.
    pub natives: Vec<DefectState>,
    /// Total native vacancies in ppma.
    pub vacancies_ppma: f64,
    /// The valence split for the resolver (every element of the model).
    pub split: Split,
    /// For a fixed Fermi level away from the dopants' own: the co-dopant amount that reaches it.
    pub reach: Option<Reach>,
    /// The crystal check.
    pub check: CrystalCheck,
}

/// Atmosphere, temperature and whether an anneal set them: the growth conditions, replaced by
/// the last of the recipe's treatments (in catalogue order) that carries Fermi conditions.
#[must_use]
pub fn effective_conditions(
    host: &HostData,
    fermi: &FermiData,
    input: &FermiInput,
    treatments: &[String],
) -> (Atmosphere, f64, bool) {
    let mut out = (
        input.atmosphere,
        fermi.growth_temperature_k(input.growth),
        false,
    );
    for t in &host.treatments {
        if let Some(c) = t.fermi
            && treatments.iter().any(|id| id == &t.id)
        {
            out = (c.atmosphere, c.temperature_k, true);
        }
    }
    out
}

/// The fractions of `element`'s species at Fermi level `ef` (eV) and thermal energy `kt` (eV),
/// in the data's species order.
///
/// Going up one charge state is favoured while the Fermi level lies below the level between
/// the two: `f(q+1) / f(q) = exp((level - ef) / kT)`.
#[must_use]
pub fn shares_at(element: &FermiElementData, ef: f64, kt: f64) -> Vec<f64> {
    let kt = kt.max(1e-6);
    let mut log_w = Vec::with_capacity(element.species.len());
    let mut acc = 0.0;
    log_w.push(acc);
    for level in &element.levels_ev {
        acc += (level - ef) / kt;
        log_w.push(acc);
    }
    let top = log_w.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    for weight in &mut log_w {
        *weight = (*weight - top).exp();
    }
    let sum: f64 = log_w.iter().sum();
    for weight in &mut log_w {
        *weight /= sum;
    }
    log_w
}

/// Mean charge by a streaming normalized weighted sum, with no trial allocation.
fn mean_charge(element: &FermiElementData, ef: f64, kt: f64) -> f64 {
    let kt = kt.max(1e-6);
    let mut level_weight = 0.0;
    let mut maximum = 0.0;
    let mut sum = 1.0;
    let mut charge = f64::from(element.charges[0]);
    for (&level, &state_charge) in element.levels_ev.iter().zip(&element.charges[1..]) {
        level_weight += (level - ef) / kt;
        if level_weight > maximum {
            let scale = (maximum - level_weight).exp();
            sum *= scale;
            charge *= scale;
            maximum = level_weight;
        }
        let weight = (level_weight - maximum).exp();
        sum += weight;
        charge = weight.mul_add(f64::from(state_charge), charge);
    }
    charge / sum
}

/// Formation energies (eV) of each charge state of a native defect at `ef`.
fn native_energies(n: &NativeDefectData, ef: f64, mu_shift: f64) -> Vec<f64> {
    let anchor = n
        .charges
        .iter()
        .position(|&c| c == n.anchor_charge)
        .unwrap_or(0);
    let mut e = vec![0.0; n.charges.len()];
    e[anchor] = n.mu_o_factor.mul_add(
        mu_shift,
        f64::from(n.anchor_charge).mul_add(ef, n.anchor_ev),
    );
    for i in anchor + 1..e.len() {
        e[i] = e[i - 1] + (ef - n.levels_ev[i - 1]);
    }
    for i in (0..anchor).rev() {
        e[i] = e[i + 1] - (ef - n.levels_ev[i]);
    }
    e
}

/// The neutrality model of one recipe at one set of conditions.
struct Model<'a> {
    fermi: &'a FermiData,
    kt: f64,
    mu_shift: f64,
    /// Dopant blocks with their density in cm^-3.
    dopants: Vec<(&'a FermiElementData, f64)>,
    /// Native charge intercepts at zero Fermi energy, including the oxygen shift.
    native_terms: Vec<(i32, f64, f64)>,
    nc: f64,
    nv: f64,
    /// cm^-3 per ppma of all atoms.
    per_ppma: f64,
}

impl Model<'_> {
    /// Native defect densities per charge state at `ef`: `(charge, cm^-3)`.
    fn natives(&self, ef: f64) -> Vec<Vec<(i32, f64)>> {
        self.fermi
            .natives
            .iter()
            .map(|n| {
                native_energies(n, ef, self.mu_shift)
                    .into_iter()
                    .zip(&n.charges)
                    .map(|(e, &q)| (q, n.sites_cm3 * (-e / self.kt).min(0.0).exp()))
                    .collect()
            })
            .collect()
    }

    /// Net charge density (cm^-3 times e) at `ef`; it falls as `ef` rises.
    fn charge(&self, ef: f64, extra: Option<(&FermiElementData, f64)>) -> f64 {
        let mut q = 0.0;
        for &(el, density) in self.dopants.iter().chain(extra.iter()) {
            q = density.mul_add(mean_charge(el, ef, self.kt), q);
        }
        for &(charge, intercept, density) in &self.native_terms {
            let energy = f64::from(charge).mul_add(ef, intercept);
            q = (f64::from(charge) * density).mul_add((-energy / self.kt).min(0.0).exp(), q);
        }
        let p = self.nv * (-ef / self.kt).exp();
        let n = self.nc * (-(self.fermi.band_gap_ev - ef) / self.kt).exp();
        let net = q + p - n;
        observe_charge(ef, net);
        net
    }

    /// The Fermi level where the net charge is zero (held inside the gap).
    fn neutral_ef(&self) -> f64 {
        self.neutral_with(None)
    }

    fn neutral_with(&self, extra: Option<(&FermiElementData, f64)>) -> f64 {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let _solve = super::super::solver::cost_tests::SolveScope::enter();
        #[cfg(all(test, not(target_arch = "wasm32")))]
        if super::super::solver::cost_tests::redundant_trial() {
            self.charge(0.0, extra);
        }
        let (mut lo, mut hi) = (0.0, self.fermi.band_gap_ev);
        if self.charge(lo, extra) <= 0.0 {
            return lo;
        }
        if self.charge(hi, extra) >= 0.0 {
            return hi;
        }
        for _ in 0..80 {
            let mid = f64::midpoint(lo, hi);
            if mid == lo || mid == hi {
                break;
            }
            if self.charge(mid, extra) > 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        f64::midpoint(lo, hi)
    }

    fn co_dopant_level(&self, co: &FermiElementData, extra_ppma: f64) -> f64 {
        self.neutral_with(Some((co, self.per_ppma * extra_ppma)))
    }

    /// The extra co-dopant needed at a target energy. The charge is affine in the
    /// added concentration at fixed energy, even though its neutrality root moves.
    fn addition_at(&self, co: &FermiElementData, target: f64, room: f64, lower: bool) -> f64 {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let affine = !super::super::solver::cost_tests::reference();
        #[cfg(not(all(test, not(target_arch = "wasm32"))))]
        let affine = true;
        if affine {
            let charge = self.charge(target, None);
            let slope = self.per_ppma * mean_charge(co, target, self.kt);
            let direct = -charge / slope;
            if slope.abs() > self.per_ppma * 1e-12 && (0.0..=room).contains(&direct) {
                let actual = self.co_dopant_level(co, direct);
                if (actual - target).abs() <= 32.0 * f64::EPSILON * target.abs().max(1.0) {
                    return direct;
                }
            }
        }
        // Near a flat term, a gap endpoint, or catastrophic cancellation, retain the
        // bracketed concentration search with the neutrality solve as its oracle.
        let (mut lo, mut hi) = (0.0, room);
        for _ in 0..60 {
            let mid = f64::midpoint(lo, hi);
            if mid == lo || mid == hi {
                break;
            }
            let level = self.co_dopant_level(co, mid);
            if (lower && level <= target) || (!lower && level >= target) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    }

    /// Total native defect amount in ppma at `ef`, per defect.
    fn native_ppma(&self, ef: f64) -> Vec<f64> {
        self.natives(ef)
            .iter()
            .map(|s| s.iter().map(|&(_, n)| n).sum::<f64>() / self.per_ppma)
            .collect()
    }
}

/// Shows every net-charge evaluation to the solver cost probe.
#[cfg(all(test, not(target_arch = "wasm32")))]
fn observe_charge(ef: f64, net: f64) {
    super::super::solver::cost_tests::count_charge(ef, net);
}

/// Nothing to observe outside the native tests.
#[cfg(not(all(test, not(target_arch = "wasm32"))))]
const fn observe_charge(_ef: f64, _net: f64) {}

/// The ppma of all atoms of `amount` of `element` in its input unit.
fn to_ppma(host: &HostData, element: &str, amount: f64) -> f64 {
    let per_ppma = 1e-6 * host.total_atom_density_cm3;
    let Some(unit) = host.element_unit(element) else {
        return 0.0;
    };
    if per_ppma <= 0.0 {
        return 0.0;
    }
    amount * host.n_site_for_unit(&unit) / per_ppma
}

/// The input-unit amount of `ppma` of `element`.
fn from_ppma(host: &HostData, element: &str, ppma: f64) -> f64 {
    let per_ppma = 1e-6 * host.total_atom_density_cm3;
    let n_unit = host
        .element_unit(element)
        .map_or(0.0, |u| host.n_site_for_unit(&u));
    if n_unit > 0.0 {
        ppma * per_ppma / n_unit
    } else {
        0.0
    }
}

/// The conditions shared by every neutrality model of one solve.
struct Ctx<'a> {
    host: &'a HostData,
    fermi: &'a FermiData,
    per_ppma: f64,
    kt: f64,
    mu_shift: f64,
}

impl<'a> Ctx<'a> {
    /// The neutrality model of `ppma` (element -> ppma).
    fn model(&self, ppma: &BTreeMap<String, f64>) -> Model<'a> {
        let t = self.kt / K_B_EV;
        let scale = (t / 300.0).powf(1.5);
        Model {
            fermi: self.fermi,
            kt: self.kt,
            mu_shift: self.mu_shift,
            dopants: self
                .fermi
                .elements
                .iter()
                .filter_map(|e| {
                    let c = ppma.get(&e.element).copied().unwrap_or(0.0);
                    (c > 0.0).then_some((e, c * self.per_ppma))
                })
                .collect(),
            native_terms: self
                .fermi
                .natives
                .iter()
                .flat_map(|defect| {
                    native_energies(defect, 0.0, self.mu_shift)
                        .into_iter()
                        .zip(&defect.charges)
                        .map(move |(intercept, &charge)| (charge, intercept, defect.sites_cm3))
                })
                .collect(),
            nc: self.fermi.carriers.nc_300k_cm3 * scale,
            nv: self.fermi.carriers.nv_300k_cm3 * scale,
            per_ppma: self.per_ppma,
        }
    }

    /// The smallest co-dopant addition that brings the dopants' Fermi level from `natural` to
    /// `target`, over every co-dopant that moves it the right way.
    fn find_reach(&self, ppma: &BTreeMap<String, f64>, natural: f64, target: f64) -> Option<Reach> {
        let want_lower = target < natural;
        let past = |ef: f64| {
            if want_lower {
                ef <= target
            } else {
                ef >= target
            }
        };
        let model = self.model(ppma);
        let mut best: Option<Reach> = None;
        for co in self
            .fermi
            .elements
            .iter()
            .filter(|e| e.co_dopant && lowers_ef(e) == want_lower)
        {
            let have = ppma.get(&co.element).copied().unwrap_or(0.0);
            let room = (co.max_ppma - have).max(0.0);
            if room <= 0.0 || !past(model.co_dopant_level(co, room)) {
                continue;
            }
            let total = have + model.addition_at(co, target, room, want_lower);
            if best.as_ref().is_none_or(|b| total < b.ppma) {
                best = Some(Reach {
                    element: co.element.clone(),
                    ppma: total,
                    amount: from_ppma(self.host, &co.element, total),
                });
            }
        }
        best
    }
}

impl Ctx<'_> {
    /// The co-dopant addition that brings the dopants' Fermi level from `natural` to `target`, or
    /// as near as a co-dopant's bound allows, with the level it gives.
    ///
    /// Among the co-dopants `addable` allows that move the level the right way: the smallest
    /// total that reaches `target`; where none reaches it, the one whose bound comes nearest.
    fn closest_reach(
        &self,
        ppma: &BTreeMap<String, f64>,
        natural: f64,
        target: f64,
        addable: &dyn Fn(&str) -> bool,
    ) -> Option<(Reach, f64)> {
        let want_lower = target < natural;
        let past = |ef: f64| {
            if want_lower {
                ef <= target
            } else {
                ef >= target
            }
        };
        // The co-dopant, the level it gives, and whether that level is the target.
        let model = self.model(ppma);
        let mut best: Option<(Reach, f64, bool)> = None;
        for co in self
            .fermi
            .elements
            .iter()
            .filter(|e| e.co_dopant && lowers_ef(e) == want_lower && addable(&e.element))
        {
            let have = ppma.get(&co.element).copied().unwrap_or(0.0);
            let room = (co.max_ppma - have).max(0.0);
            if room <= 0.0 {
                continue;
            }
            let at_bound = model.co_dopant_level(co, room);
            if (at_bound - natural).abs() < 1e-9 {
                continue;
            }
            let arrives = past(at_bound);
            let (added, level) = if arrives {
                (model.addition_at(co, target, room, want_lower), target)
            } else {
                (room, at_bound)
            };
            let total = have + added;
            let better = best
                .as_ref()
                .is_none_or(
                    |(kept, kept_level, kept_arrives)| match (arrives, *kept_arrives) {
                        (true, true) => total < kept.ppma,
                        (false, false) => (level - target).abs() < (kept_level - target).abs(),
                        (now, _) => now,
                    },
                );
            if better {
                let reach = Reach {
                    element: co.element.clone(),
                    ppma: total,
                    amount: from_ppma(self.host, &co.element, total),
                };
                best = Some((reach, level, arrives));
            }
        }
        best.map(|(reach, level, _)| (reach, level))
    }
}

/// Whether adding the element lowers the Fermi level (an acceptor: no positive charge state).
fn lowers_ef(e: &FermiElementData) -> bool {
    e.charges.iter().all(|&c| c <= 0)
}

/// Everything one solve needs: the context, the conditions and the recipe in ppma.
struct Setup<'a> {
    ctx: Ctx<'a>,
    atmosphere: Atmosphere,
    temperature_k: f64,
    annealed: bool,
    mu_o_ev: f64,
    ppma: BTreeMap<String, f64>,
}

fn setup<'a>(
    host: &'a HostData,
    fermi: &'a FermiData,
    amounts: &BTreeMap<String, f64>,
    input: &FermiInput,
    treatments: &[String],
) -> Setup<'a> {
    let (atmosphere, temperature_k, annealed) =
        effective_conditions(host, fermi, input, treatments);
    let mu_o_ev = fermi.oxygen.at(temperature_k, fermi.po2_atm(atmosphere));
    let ppma = fermi
        .elements
        .iter()
        .map(|e| {
            let a = amounts.get(&e.element).copied().unwrap_or(0.0);
            (e.element.clone(), to_ppma(host, &e.element, a).max(0.0))
        })
        .collect();
    Setup {
        ctx: Ctx {
            host,
            fermi,
            per_ppma: 1e-6 * host.total_atom_density_cm3,
            kt: K_B_EV * temperature_k,
            mu_shift: mu_o_ev - fermi.oxygen.ref_ev,
        },
        atmosphere,
        temperature_k,
        annealed,
        mu_o_ev,
        ppma,
    }
}

/// The split of every element of the model at Fermi level `ef`.
fn split_at(fermi: &FermiData, ef: f64, kt: f64) -> Split {
    fermi
        .elements
        .iter()
        .map(|e| {
            (
                e.element.clone(),
                e.species
                    .iter()
                    .cloned()
                    .zip(shares_at(e, ef, kt))
                    .collect(),
            )
        })
        .collect()
}

/// The charge states of the elements the recipe holds.
fn element_states(
    fermi: &FermiData,
    ppma: &BTreeMap<String, f64>,
    ef: f64,
    kt: f64,
) -> Vec<ElementState> {
    fermi
        .elements
        .iter()
        .filter_map(|e| {
            let c = ppma.get(&e.element).copied().unwrap_or(0.0);
            (c > 0.0).then(|| ElementState {
                element: e.element.clone(),
                ppma: c,
                shares: e
                    .species
                    .iter()
                    .zip(shares_at(e, ef, kt))
                    .map(|(s, fraction)| SpeciesShare {
                        species: s.clone(),
                        fraction,
                    })
                    .collect(),
                levels_ev: e.levels_ev.clone(),
                estimated: e.has_estimated_level(),
            })
        })
        .collect()
}

/// The Fermi level a recipe's growth chemistry uses: the fixed one, or the dopants' own.
fn used_ef(fermi: &FermiData, input: &FermiInput, natural: impl FnOnce() -> f64) -> f64 {
    match input.mode {
        // `NaN.clamp(..)` is NaN, so a NaN level falls back to the dopants' own.
        FermiMode::Fixed { ef_ev } if !ef_ev.is_nan() => ef_ev.clamp(0.0, fermi.band_gap_ev),
        FermiMode::FromDopants | FermiMode::Fixed { .. } => natural(),
    }
}

/// The valence split of a recipe's growth chemistry: the resolver's path (no co-dopant search,
/// no check; a fixed Fermi level needs no neutrality solve at all).
///
/// Empty for a host without a Fermi block.
#[must_use]
pub fn split_for(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    input: &FermiInput,
    treatments: &[String],
) -> Split {
    let Some(fermi) = host.fermi.as_ref() else {
        return Split::new();
    };
    let s = setup(host, fermi, amounts, input, treatments);
    let ef = used_ef(fermi, input, || s.ctx.model(&s.ppma).neutral_ef());
    split_at(fermi, ef, s.ctx.kt)
}

/// Solves the growth chemistry of a recipe, with the co-dopant reach and the crystal check.
///
/// `amounts` holds the recipe's clamped amounts keyed by element, in each element's input unit;
/// `treatments` the recipe's treatment ids. Returns `None` for a host without a Fermi block.
#[must_use]
pub fn solve(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    input: &FermiInput,
    treatments: &[String],
) -> Option<FermiState> {
    let fermi = host.fermi.as_ref()?;
    let s = setup(host, fermi, amounts, input, treatments);
    let kt = s.ctx.kt;
    let m = s.ctx.model(&s.ppma);
    let natural = m.neutral_ef();
    let ef = used_ef(fermi, input, || natural);
    let fixed = matches!(input.mode, FermiMode::Fixed { .. });
    let reach = if fixed && (ef - natural).abs() > fermi.check.ef_tolerance_ev {
        s.ctx.find_reach(&s.ppma, natural, ef)
    } else {
        None
    };
    let elements = element_states(fermi, &s.ppma, ef, kt);
    let natives: Vec<DefectState> = fermi
        .natives
        .iter()
        .zip(m.native_ppma(ef))
        .map(|(n, ppma)| DefectState {
            id: n.id.clone(),
            name: n.name.clone(),
            ppma,
        })
        .collect();
    let vacancies_ppma = natives.iter().map(|d| d.ppma).sum();
    let check = check::check(
        fermi,
        &CheckInput {
            temperature_k: s.temperature_k,
            atmosphere: s.atmosphere,
            growth: input.growth,
            ef,
            natural_ef: natural,
            fixed,
            reach: reach.as_ref(),
            elements: &elements,
            vacancies_ppma,
        },
    );
    Some(FermiState {
        ef_ev: ef,
        natural_ef_ev: natural,
        temperature_k: s.temperature_k,
        atmosphere: s.atmosphere,
        annealed: s.annealed,
        mu_o_ev: s.mu_o_ev,
        elements,
        natives,
        vacancies_ppma,
        split: split_at(fermi, ef, kt),
        reach,
        check,
    })
}

/// The Fermi level the amounts give by themselves under the conditions of `input` (its mode is
/// not read: the level always follows the amounts here).
///
/// `amounts` and `treatments` as for [`solve`]. Returns `None` for a host without a Fermi block.
#[must_use]
pub fn natural_ef(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    input: &FermiInput,
    treatments: &[String],
) -> Option<f64> {
    let fermi = host.fermi.as_ref()?;
    let s = setup(host, fermi, amounts, input, treatments);
    Some(s.ctx.model(&s.ppma).neutral_ef())
}

/// The co-dopant that brings a recipe's Fermi level to `target_ef_ev`, or as near as its bound
/// allows ([`CoDopantMove`]).
///
/// `amounts` and `treatments` as for [`solve`]; the mode of `input` is not read. `addable` says
/// which co-dopants may be added or raised (a recipe's locked ones may not). Returns `None` for a
/// host without a Fermi block.
#[must_use]
pub fn co_dopant_towards(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    input: &FermiInput,
    treatments: &[String],
    target_ef_ev: f64,
    addable: &dyn Fn(&str) -> bool,
) -> Option<CoDopantMove> {
    let fermi = host.fermi.as_ref()?;
    let s = setup(host, fermi, amounts, input, treatments);
    let natural = s.ctx.model(&s.ppma).neutral_ef();
    let target = target_ef_ev.clamp(0.0, fermi.band_gap_ev);
    let moved = if (target - natural).abs() > fermi.check.ef_tolerance_ev {
        s.ctx.closest_reach(&s.ppma, natural, target, addable)
    } else {
        None
    };
    let (co_dopant, ef_ev) = moved.map_or((None, natural), |(reach, level)| (Some(reach), level));
    Some(CoDopantMove {
        natural_ef_ev: natural,
        co_dopant,
        ef_ev,
    })
}

#[cfg(test)]
mod reference_tests;

/// Fermi level of the undoped host grown by `growth` in `atmosphere` (a reference for the UI).
#[must_use]
pub fn undoped_ef(host: &HostData, atmosphere: Atmosphere, growth: Growth) -> Option<f64> {
    let input = FermiInput {
        mode: FermiMode::FromDopants,
        atmosphere,
        growth,
    };
    solve(host, &BTreeMap::new(), &input, &[]).map(|s| s.natural_ef_ev)
}
