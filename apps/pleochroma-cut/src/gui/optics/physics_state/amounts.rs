use super::{DEFAULT_PATH_MM, GIRDLE_PATH_FACTOR, LOG_SPAN, PATH_RANGE_MM};
use pleochroma::optics::chromophore::{ChromophoreData, ColorRecipe, HostData};

/// The default reference path for a design whose girdle is `stone_width_mm` (`<= 0`: no design),
/// limited to [`PATH_RANGE_MM`].
#[must_use]
pub fn default_reference_path_mm(stone_width_mm: f32) -> f32 {
    let wanted = if stone_width_mm > 0.0 {
        stone_width_mm * GIRDLE_PATH_FACTOR
    } else {
        DEFAULT_PATH_MM
    };
    wanted.clamp(PATH_RANGE_MM.0, PATH_RANGE_MM.1)
}

/// Log-scale slider position `0..=1` of `amount` in `[0, max]`.
#[must_use]
pub fn amount_to_pos(amount: f64, max: f64) -> f64 {
    let c_min = LOG_SPAN * max;
    if max <= 0.0 || amount <= c_min {
        return 0.0;
    }
    (amount / c_min).log(max / c_min).clamp(0.0, 1.0)
}

/// Inverse of [`amount_to_pos`]; position 0 is exactly 0.
#[must_use]
pub fn pos_to_amount(pos: f64, max: f64) -> f64 {
    if max <= 0.0 || !pos.is_finite() || pos <= 0.0 {
        return 0.0;
    }
    let c_min = LOG_SPAN * max;
    (c_min * (max / c_min).powf(pos.min(1.0))).min(max)
}

/// The unit an item's amount is entered in.
#[must_use]
pub fn item_unit(host: &HostData, id: &str) -> String {
    if host.end_members.iter().any(|m| m.id == id) {
        "mol_fraction".to_string()
    } else {
        host.element_unit(id).unwrap_or_default()
    }
}

/// A human label for a concentration unit.
#[must_use]
pub fn unit_label(unit: &str) -> String {
    if let Some(oxide) = unit.strip_prefix("wt_pct_oxide:") {
        return format!("wt% {oxide}");
    }
    match unit {
        "ppm_site" => "ppm".to_string(),
        "ppma_all" => "ppma".to_string(),
        "mol_fraction" => "mol fraction".to_string(),
        other => other.to_string(),
    }
}

/// `amount` with its unit, e.g. `0.200 wt% Cr2O3`, `80 ppm`.
#[must_use]
pub fn format_amount(amount: f64, unit: &str) -> String {
    let number = if unit.starts_with("wt_pct_oxide:") || unit == "mol_fraction" {
        format!("{amount:.3}")
    } else if amount >= 100.0 {
        format!("{amount:.0}")
    } else {
        format!("{amount:.1}")
    };
    format!("{number} {}", unit_label(unit))
}

/// The elements/end members a chromophore is driven by -- the same ids
/// `ChromophoreCatalogue::selectable_elements` offers, including the compensator of an
/// intervalence pair (e.g. Mg, which binds the Ti4+ of the Fe2+-Ti4+ pair).
#[must_use]
pub fn drivers(c: &ChromophoreData) -> Vec<String> {
    let mut ids = absorbers(c);
    if c.kind == "ivct_pair"
        && let Some(comp) = &c.compensator
    {
        ids.push(comp.element.clone());
    }
    ids
}

/// The elements/end members whose presence makes a chromophore absorb: [`drivers`] without
/// a pair's compensator, which on its own creates nothing.
pub(super) fn absorbers(c: &ChromophoreData) -> Vec<String> {
    match c.kind.as_str() {
        "end_member" => c.end_member.iter().cloned().collect(),
        "ivct_pair" => c.pair_elements().into_iter().map(str::to_owned).collect(),
        _ if c.conc_unit == "intensity" => Vec::new(),
        _ => c.elements.clone(),
    }
}

/// A typical amount of `id` in its own unit, the `c_ref` of the fractions view: the largest
/// `conc_typical` upper bound of the offered chromophores it drives (converted into the item's
/// unit), or a tenth of the maximum when the data give none.
#[must_use]
pub fn typical_amount(host: &HostData, id: &str) -> f64 {
    let max = host.element_conc_max(id);
    if host.end_members.iter().any(|m| m.id == id) {
        let typical = host
            .chromophores
            .iter()
            .filter(|c| c.is_offered() && c.end_member.as_deref() == Some(id))
            .filter_map(|c| c.conc_typical.map(|t| t[1]))
            .fold(0.0_f64, f64::max);
        return if typical > 0.0 {
            typical.min(max)
        } else {
            0.25 * max
        };
    }
    let unit = item_unit(host, id);
    let n_in = host.n_site_for_unit(&unit);
    let mut best = 0.0_f64;
    if n_in > 0.0 {
        for c in &host.chromophores {
            if !c.is_offered() || !drivers(c).iter().any(|d| d == id) {
                continue;
            }
            if let Some(t) = c.conc_typical {
                best = best.max(t[1] * host.n_site_for_unit(&c.conc_unit) / n_in);
            }
        }
    }
    if best > 0.0 { best.min(max) } else { 0.1 * max }
}

/// How much of `id`, in its own unit, makes one unit of its share.
///
/// It is one mole fraction for an end member, so that moving a share between end members keeps
/// their sum; else one ppma of all atoms with growth chemistry (so the shares are shares of the
/// dopant atoms); else a typical amount.
pub(super) fn share_unit_size(host: &HostData, id: &str, growth: bool) -> f64 {
    if host.end_members.iter().any(|m| m.id == id) {
        return 1.0;
    }
    if growth {
        let n_in = host.n_site_for_unit(&item_unit(host, id));
        let n_ppma = host.n_site_for_unit("ppma_all");
        if n_in > 0.0 && n_ppma > 0.0 {
            return n_ppma / n_in;
        }
    }
    typical_amount(host, id).max(1e-12)
}

/// The shares of a recipe's items: `(id, amount in share units)`.
pub(super) fn share_units(host: &HostData, recipe: &ColorRecipe) -> Vec<(String, f64)> {
    let growth = recipe.fermi.is_some() && host.fermi.is_some();
    recipe
        .entries
        .iter()
        .map(|e| {
            (
                e.id.clone(),
                e.amount / share_unit_size(host, &e.id, growth),
            )
        })
        .collect()
}

/// The amounts, in share units, after item `own` was dragged to `fraction` of the total.
///
/// `member[i]`: item `i` is an end member; together they hold at most 1 unit. The others keep
/// their proportions, or take equal parts when they hold nothing. The share of `own` stops
/// where the others can take no more, and at its own cap, which wins over the first stop.
pub(super) fn shared_out(
    units: &[f64],
    caps: &[f64],
    member: &[bool],
    own: usize,
    fraction: f64,
) -> Vec<f64> {
    debug_assert_eq!(units.len(), caps.len(), "one cap for every item");
    debug_assert_eq!(units.len(), member.len(), "one flag for every item");
    let count = units.len();
    let total: f64 = units.iter().sum();
    let others: f64 = (0..count).filter(|&i| i != own).map(|i| units[i]).sum();
    let weights: Vec<f64> = (0..count)
        .map(|i| {
            if i == own {
                0.0
            } else if others > 0.0 {
                units[i]
            } else {
                1.0
            }
        })
        .collect();
    // What the other items can hold together, the end members at most the whole crystal.
    let room = |end_members: bool| -> f64 {
        (0..count)
            .filter(|&i| weights[i] > 0.0 && member[i] == end_members)
            .map(|i| caps[i])
            .sum()
    };
    let free = room(false);
    let mixed = room(true).min(1.0);
    let kept = (fraction.clamp(0.0, 1.0) * total)
        .max(total - free - mixed)
        .max(0.0)
        .min(caps[own]);
    // The end members among the others go in as one item, then share its result.
    let budget = (1.0 - if member[own] { kept } else { 0.0 }).max(0.0);
    let only = |end_members: bool| -> Vec<f64> {
        (0..count)
            .map(|i| {
                if member[i] == end_members {
                    weights[i]
                } else {
                    0.0
                }
            })
            .collect()
    };
    let member_weights = only(true);
    let mut outer_weights = only(false);
    outer_weights.push(member_weights.iter().sum());
    let mut outer_caps = caps.to_vec();
    outer_caps.push(budget.min(room(true)));
    let outer = fill_rest(&outer_weights, &outer_caps, total - kept);
    let inner = fill_rest(&member_weights, caps, outer[count]);
    (0..count)
        .map(|i| {
            if i == own {
                kept
            } else if member[i] {
                inner[i]
            } else {
                outer[i]
            }
        })
        .collect()
}

/// Splits `rest` among items in proportion to `weights`, none above its cap.
///
/// An item that would pass its cap stays there, and the others share what is left in their
/// proportions. An item of weight 0 gets nothing. What no item can take is left out (the sum
/// is then the sum of the caps of the weighted items).
pub(super) fn fill_rest(weights: &[f64], caps: &[f64], rest: f64) -> Vec<f64> {
    debug_assert_eq!(weights.len(), caps.len(), "one cap for every weight");
    let mut filled = vec![0.0; weights.len()];
    let mut open: Vec<usize> = (0..weights.len()).filter(|&i| weights[i] > 0.0).collect();
    let mut rest = rest.max(0.0);
    while !open.is_empty() {
        let weight: f64 = open.iter().map(|&i| weights[i]).sum();
        let full: Vec<usize> = open
            .iter()
            .copied()
            .filter(|&i| rest * weights[i] / weight >= caps[i])
            .collect();
        if full.is_empty() {
            for &i in &open {
                filled[i] = rest * weights[i] / weight;
            }
            break;
        }
        for &i in &full {
            filled[i] = caps[i];
            rest = (rest - caps[i]).max(0.0);
        }
        open.retain(|i| !full.contains(i));
    }
    filled
}
