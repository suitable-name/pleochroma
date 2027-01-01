//! The segmentation of the views into color clusters: steps 1 and 2 of the suggestion pipeline
//! described in [`super::suggest`] (k-means, then smoothing with a Potts prior).

use pleochroma::{
    color::body_color::xyz_to_lab,
    optics::zoning::{MAX_PRISM_SIDES, MIN_PRISM_SIDES},
};

use super::suggest::{
    NO_LABEL, Segmentation, SuggestError, SuggestKind, SuggestOptions, SuggestView, ViewLabels,
};

/// A cluster count whose inertia is at most this fraction of the total variance is kept without
/// testing for an elbow.
const GOOD_ENOUGH: f64 = 0.05;

fn validate(views: &[SuggestView], options: &SuggestOptions) -> Result<SuggestKind, SuggestError> {
    let bad = SuggestError::BadOptions;
    let (lo, hi) = options.k.map_or((options.k_min, options.k_max), |k| (k, k));
    if lo < 1 || hi < lo || hi > 8 {
        return Err(bad("the cluster count must be between 1 and 8"));
    }
    if !(options.elbow.is_finite() && options.elbow > 0.0 && options.elbow <= 1.0) {
        return Err(bad("the elbow ratio must be in (0, 1]"));
    }
    if !(options.smoothness.is_finite() && options.smoothness >= 0.0) {
        return Err(bad("the smoothness weight must not be negative"));
    }
    if !(options.fit_tolerance_fraction.is_finite() && options.fit_tolerance_fraction > 0.0) {
        return Err(bad("the fit tolerance must be positive"));
    }
    if options
        .c_axis
        .is_some_and(|axis| axis.try_normalize().is_none())
    {
        return Err(bad(
            "the crystal axis must be a finite vector that is not zero",
        ));
    }
    if options
        .prism_sides
        .iter()
        .any(|sides| !(MIN_PRISM_SIDES..=MAX_PRISM_SIDES).contains(sides))
    {
        return Err(bad("a prism has 3 to 12 sides"));
    }
    let kind = views
        .first()
        .map(|v| v.kind)
        .ok_or(SuggestError::NoPixels)?;
    for v in views {
        if v.kind != kind {
            return Err(SuggestError::MixedKinds);
        }
        let n = v.grid.width * v.grid.height;
        if v.values.len() != n || v.valid.len() != n || n == 0 {
            return Err(SuggestError::BadView(v.view));
        }
    }
    Ok(kind)
}

/// The clustering feature of a pixel.
fn feature(kind: SuggestKind, rgb: [f32; 3]) -> [f64; 3] {
    let clean = |value: f32| {
        if value.is_finite() {
            f64::from(value)
        } else {
            0.0
        }
    };
    let (red, green, blue) = (clean(rgb[0]), clean(rgb[1]), clean(rgb[2]));
    match kind {
        SuggestKind::Residual => [red, green, blue],
        SuggestKind::Transmittance => {
            let (red, green, blue) = (red.max(0.0), green.max(0.0), blue.max(0.0));
            // Named products keep the sums plain adds (no fused multiply-add: same bits as before).
            let row = |weights: [f64; 3]| {
                let (from_red, from_green, from_blue) =
                    (weights[0] * red, weights[1] * green, weights[2] * blue);
                from_red + from_green + from_blue
            };
            let big_x = row([0.412_456_4, 0.357_576_1, 0.180_437_5]);
            let big_y = row([0.212_672_9, 0.715_152_2, 0.072_175_0]);
            let big_z = row([0.019_333_9, 0.119_192_0, 0.950_304_1]);
            xyz_to_lab([big_x, big_y, big_z], [0.950_47, 1.0, 1.088_83])
        }
    }
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (
        (a[0] - b[0]).powi(2),
        (a[1] - b[1]).powi(2),
        (a[2] - b[2]).powi(2),
    );
    dx + dy + dz
}

struct KMeans {
    centres: Vec<[f64; 3]>,
    assign: Vec<u8>,
    inertia: f64,
}

fn nearest(centres: &[[f64; 3]], f: [f64; 3]) -> u8 {
    let mut best = 0_usize;
    let mut best_d = f64::INFINITY;
    for (j, c) in centres.iter().enumerate() {
        let d = dist2(f, *c);
        if d < best_d {
            best_d = d;
            best = j;
        }
    }
    u8::try_from(best).expect("a cluster index fits in u8 (labels are bytes)")
}

#[cfg(test)]
thread_local! {
    /// How many times this thread sorted pixels for the seeds (once per input, not
    /// once per cluster count).
    static SORTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of pixel sorts this thread made so far.
#[cfg(test)]
pub(super) fn sorts_run() -> usize {
    SORTS.with(std::cell::Cell::get)
}

/// The indices of the features sorted by their three channels (ties by index): the order the
/// quantile seeds are taken from. It does not depend on the cluster count.
fn sorted_order(features: &[[f64; 3]]) -> Vec<usize> {
    #[cfg(test)]
    SORTS.with(|count| count.set(count.get() + 1));
    let mut order: Vec<usize> = (0..features.len()).collect();
    order.sort_by(|&i, &j| {
        features[i][0]
            .total_cmp(&features[j][0])
            .then(features[i][1].total_cmp(&features[j][1]))
            .then(features[i][2].total_cmp(&features[j][2]))
            .then(i.cmp(&j))
    });
    order
}

/// Lloyd's algorithm from quantile seeds of the pixels in `order` (see [`sorted_order`]).
fn kmeans(features: &[[f64; 3]], order: &[usize], k: usize, iterations: usize) -> KMeans {
    let n = features.len();
    let mut centres: Vec<[f64; 3]> = (0..k)
        .map(|j| {
            let pos = pleochroma::cast::f64_to_usize(((j as f64 + 0.5) / k as f64) * n as f64);
            features[order[pos.min(n - 1)]]
        })
        .collect();
    let mut assign = vec![NO_LABEL; n];
    for _ in 0..iterations.max(1) {
        let mut changed = false;
        for (i, f) in features.iter().enumerate() {
            let a = nearest(&centres, *f);
            if a != assign[i] {
                assign[i] = a;
                changed = true;
            }
        }
        let mut sums = vec![[0.0_f64; 3]; k];
        let mut counts = vec![0_usize; k];
        for (i, f) in features.iter().enumerate() {
            let a = usize::from(assign[i]);
            for c in 0..3 {
                sums[a][c] += f[c];
            }
            counts[a] += 1;
        }
        for j in 0..k {
            if counts[j] > 0 {
                let m = counts[j] as f64;
                centres[j] = [sums[j][0] / m, sums[j][1] / m, sums[j][2] / m];
            }
        }
        if !changed {
            break;
        }
    }
    let mut inertia = 0.0;
    for (i, f) in features.iter().enumerate() {
        assign[i] = nearest(&centres, *f);
        inertia += dist2(*f, centres[usize::from(assign[i])]);
    }
    KMeans {
        centres,
        assign,
        inertia,
    }
}

/// The clustering that was kept, and the inertia of every count that had to be run to decide.
struct Chosen {
    run: KMeans,
    k: usize,
    tried: Vec<(usize, f64)>,
}

/// The sum of squared distances of the features from their mean.
fn total_variance(features: &[[f64; 3]]) -> f64 {
    let m = features.len() as f64;
    let mut sum = [0.0_f64; 3];
    for f in features {
        for c in 0..3 {
            sum[c] += f[c];
        }
    }
    let mean = [sum[0] / m, sum[1] / m, sum[2] / m];
    features.iter().map(|f| dist2(*f, mean)).sum()
}

/// Runs the cluster counts `ks` (ascending, not empty) one after the other and keeps the first
/// that explains all but 5 % of the variance about the global mean, or whose next count does not
/// reduce its inertia below the elbow fraction (else the largest). A count is run only when the
/// rule needs it; the pixels are sorted once.
fn choose_count(features: &[[f64; 3]], ks: &[usize], options: &SuggestOptions) -> Chosen {
    let order = sorted_order(features);
    let total = total_variance(features);
    let run_of = |k: usize| kmeans(features, &order, k, options.kmeans_iterations);
    let mut current = run_of(ks[0]);
    let mut tried = vec![(ks[0], current.inertia)];
    let mut index = 0;
    while index + 1 < ks.len() && current.inertia > GOOD_ENOUGH * total {
        let next = run_of(ks[index + 1]);
        tried.push((ks[index + 1], next.inertia));
        if next.inertia > options.elbow * current.inertia {
            break;
        }
        current = next;
        index += 1;
    }
    Chosen {
        run: current,
        k: ks[index],
        tried,
    }
}

fn neighbour_labels(labels: &[u8], w: usize, h: usize, x: usize, y: usize) -> [u8; 4] {
    let at = |xx: isize, yy: isize| -> u8 {
        if xx < 0 || yy < 0 || xx >= w.cast_signed() || yy >= h.cast_signed() {
            NO_LABEL
        } else {
            labels[yy.cast_unsigned() * w + xx.cast_unsigned()]
        }
    };
    let (xi, yi) = (x.cast_signed(), y.cast_signed());
    [
        at(xi - 1, yi),
        at(xi + 1, yi),
        at(xi, yi - 1),
        at(xi, yi + 1),
    ]
}

/// Iterated conditional modes with a Potts prior: raster sweeps in which every used pixel takes
/// the label that minimises `|x - mu|^2 / (2 sigma^2) + beta * (neighbours with another label)`.
fn smooth_labels(
    views: &[SuggestView],
    per_view: &[Vec<[f64; 3]>],
    centres: &[[f64; 3]],
    sigma2: f64,
    options: &SuggestOptions,
    labels: &mut [Vec<u8>],
) {
    let cluster_count =
        u8::try_from(centres.len()).expect("a cluster count fits in u8 (labels are bytes)");
    for _ in 0..options.icm_sweeps {
        let mut changed = false;
        for (slot, view) in views.iter().enumerate() {
            let (width, height) = (view.grid.width, view.grid.height);
            for row in 0..height {
                for col in 0..width {
                    let pixel = row * width + col;
                    let current = labels[slot][pixel];
                    if current == NO_LABEL {
                        continue;
                    }
                    let feature = per_view[slot][pixel];
                    let neighbours = neighbour_labels(&labels[slot], width, height, col, row);
                    let energy = |label: u8| -> f64 {
                        let differing = neighbours
                            .iter()
                            .filter(|n| **n != NO_LABEL && **n != label)
                            .count();
                        let penalty = options.smoothness * differing as f64;
                        dist2(feature, centres[usize::from(label)]) / (2.0 * sigma2) + penalty
                    };
                    let mut best = current;
                    let mut best_energy = energy(current);
                    for label in 0..cluster_count {
                        let candidate = energy(label);
                        if candidate < best_energy - 1e-12 {
                            best_energy = candidate;
                            best = label;
                        }
                    }
                    if best != current {
                        labels[slot][pixel] = best;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Segments the views into color clusters (module docs of [`super::suggest`], steps 1 and 2).
///
/// A count of 1 is a valid result: when two clusters do not explain enough more of the variance
/// than one (the elbow rule), the images show no structure and there is nothing to suggest.
///
/// # Errors
///
/// [`SuggestError`] for bad settings, views that do not match their grids, mixed image kinds, or
/// fewer valid pixels than clusters.
///
/// # Panics
///
/// Never in practice: the cluster count is at most 8, so converting a cluster index to a byte
/// label cannot fail.
pub fn segment_views(
    views: &[SuggestView],
    options: &SuggestOptions,
) -> Result<Segmentation, SuggestError> {
    let kind = validate(views, options)?;
    let per_view: Vec<Vec<[f64; 3]>> = views
        .iter()
        .map(|v| v.values.iter().map(|rgb| feature(kind, *rgb)).collect())
        .collect();
    let mut pooled = Vec::new();
    let mut origin: Vec<(usize, usize)> = Vec::new();
    for (slot, v) in views.iter().enumerate() {
        for (p, ok) in v.valid.iter().enumerate() {
            if *ok {
                pooled.push(per_view[slot][p]);
                origin.push((slot, p));
            }
        }
    }
    let ks: Vec<usize> = options
        .k
        .map_or_else(|| (options.k_min..=options.k_max).collect(), |k| vec![k]);
    let top = *ks.last().unwrap_or(&2);
    if pooled.len() < top.max(2) {
        return Err(SuggestError::NoPixels);
    }
    let Chosen { run, k, tried } = choose_count(&pooled, &ks, options);

    // Number the clusters by the first channel of their centre, ascending.
    let mut order: Vec<usize> = (0..k).collect();
    order.sort_by(|&a, &b| {
        run.centres[a][0]
            .total_cmp(&run.centres[b][0])
            .then(a.cmp(&b))
    });
    let mut rank = vec![0_u8; k];
    for (new, &old) in order.iter().enumerate() {
        rank[old] = u8::try_from(new).expect("a cluster index fits in u8 (labels are bytes)");
    }
    let centres: Vec<[f64; 3]> = order.iter().map(|&old| run.centres[old]).collect();
    let mut labels: Vec<Vec<u8>> = views
        .iter()
        .map(|v| vec![NO_LABEL; v.grid.width * v.grid.height])
        .collect();
    for (i, &(slot, p)) in origin.iter().enumerate() {
        labels[slot][p] = rank[usize::from(run.assign[i])];
    }
    let sigma2 = (run.inertia / (3.0 * pooled.len() as f64)).max(1e-9);
    smooth_labels(views, &per_view, &centres, sigma2, options, &mut labels);

    let mut used = vec![false; k];
    for l in labels.iter().flatten() {
        if *l != NO_LABEL {
            used[usize::from(*l)] = true;
        }
    }
    Ok(Segmentation {
        k: used.iter().filter(|u| **u).count(),
        centres,
        inertia: tried,
        views: views
            .iter()
            .zip(labels)
            .map(|(v, labels)| ViewLabels {
                view: v.view,
                width: v.grid.width,
                height: v.grid.height,
                labels,
            })
            .collect(),
    })
}
