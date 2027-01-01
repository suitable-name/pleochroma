//! Run the ignored CPU or WGPU measurement in a fresh test process for each layout.
//! Set `PLEOCHROMA_PPO_MEASURE_TIERS` (default 32) and run once for each
//! `PLEOCHROMA_PPO_MEASURE_LAYOUT` value (`bucket` and `cap`). Use `--nocapture`.
//! First-update latency includes any first-use compilation; shared driver caches may already
//! be warm. The steady measurements include the same model readback used to finish the first
//! update. Packed input bytes and score entries come from the actual batch width.

use super::*;
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

const ROWS: usize = 16;
const REPEATS: usize = 6;

fn measure(build: fn(ModelShape, PpoConfig) -> Result<BurnTrainer, TrainError>, backend: &str) {
    let tiers = std::env::var("PLEOCHROMA_PPO_MEASURE_TIERS")
        .map_or(32, |value| value.parse::<usize>().unwrap());
    assert!((1..=CAP).contains(&tiers));
    let layout = std::env::var("PLEOCHROMA_PPO_MEASURE_LAYOUT").unwrap_or_else(|_| "bucket".into());
    let force_cap = match layout.as_str() {
        "bucket" => false,
        "cap" => true,
        _ => panic!("PLEOCHROMA_PPO_MEASURE_LAYOUT must be bucket or cap"),
    };
    let shape = ModelShape {
        d_model: 64,
        num_layers: 3,
        ..shape(CAP)
    };
    let mut trainer = build(shape, PpoConfig::default()).unwrap();
    let weights = fixture_weights(shape);
    trainer.load_weights(&weights).unwrap();

    let counts: Vec<_> = (0..ROWS)
        .map(|row| tiers.saturating_sub(row % 4).max(1))
        .collect();
    let data = fixture(&counts, CAP);
    let order: Vec<_> = (0..ROWS).collect();

    let baseline_device = drm_bytes();
    let baseline_rss = rss_high_water_bytes();
    let stop = AtomicBool::new(false);
    let (width, times, peak_device) = thread::scope(|scope| {
        let probe = scope.spawn(|| {
            let mut peak = baseline_device;
            while !stop.load(Ordering::Relaxed) {
                peak = peak.max(drm_bytes());
                thread::sleep(Duration::from_millis(5));
            }
            peak.max(drm_bytes())
        });
        let samples = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            measure_updates(&mut trainer, weights, &data, &order, force_cap)
        }));
        stop.store(true, Ordering::Relaxed);
        let peak_device = probe.join().unwrap();
        let (width, times) = samples.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        (width, times, peak_device)
    });

    let [first, mut steady @ ..] = times;
    steady.sort_by(f64::total_cmp);
    let middle = steady[steady.len() / 2];
    let input_bytes = ROWS * (DG + width * (DT + 3) + 3) * size_of::<f32>();
    let score_entries = ROWS * shape.num_heads * (1 + width).pow(2);
    let peak_rss = rss_high_water_bytes();
    eprintln!(
        "{backend} {layout} rows={ROWS} real_max={tiers} width={width} packed_input_bytes={input_bytes} \
         attention_score_entries_per_layer={score_entries} first_ms={first:.3} \
         steady_median_ms={middle:.3} steady_min_ms={:.3} steady_max_ms={:.3} \
         steady_rows_per_second={:.1} rss_hwm_bytes={baseline_rss:?}->{peak_rss:?} \
         drm_allocated_bytes_sampled={baseline_device:?}->{peak_device:?}",
        steady[0],
        steady[steady.len() - 1],
        ROWS as f64 * 1000.0 / middle,
    );
}

fn reference_log_probs(weights: &GemstoneSetAttentionNetwork, data: &Data) -> Vec<f32> {
    (0..data.states.len())
        .map(|row| {
            let state = &data.states[row];
            let n = data.n_tiers[row];
            let tiers: Vec<_> = state[DG..DG + n * DT]
                .as_chunks::<DT>()
                .0
                .iter()
                .map(|chunk| chunk.as_slice().to_vec())
                .collect();
            let (policy, _) = weights.forward(&tiers, &state[..DG]).unwrap();
            policy.log_prob_masked(&data.actions[row], &data.free_tiers[row])
        })
        .collect()
}

fn measure_updates(
    trainer: &mut BurnTrainer,
    mut weights: GemstoneSetAttentionNetwork,
    data: &Data,
    order: &[usize],
    force_cap: bool,
) -> (usize, [f64; REPEATS]) {
    let mut times = [0.0; REPEATS];
    let mut width = 0;
    for elapsed in &mut times {
        // Refresh the behavior probabilities from the model that will take this step.
        // The pure forward stays outside the timer and does not warm Burn's kernels.
        let old_log_probs = reference_log_probs(&weights, data);
        let batch = data.batch(&old_log_probs);
        batch.validate(DG, DT, CAP).unwrap();
        let start = Instant::now();
        let packed = if force_cap {
            trainer.pack_at_width(&batch, order, CAP)
        } else {
            trainer.pack(&batch, order)
        };
        width = packed.actions.dims()[1];
        assert!(
            !trainer
                .train_packed(packed, 0.0)
                .unwrap()
                .into_metrics()
                .early_stopped
        );
        // Read all parameters to finish pending optimizer work on asynchronous devices.
        weights = trainer.model.export_to_set_attention().unwrap();
        *elapsed = start.elapsed().as_secs_f64() * 1000.0;
    }
    assert_eq!(trainer.update_count(), REPEATS as u64);
    (width, times)
}

fn kib_field(contents: &str, key: &str) -> Option<u64> {
    let tail = contents.lines().find_map(|line| line.strip_prefix(key))?;
    let mut fields = tail.split_whitespace();
    let value = fields.next()?.parse::<u64>().ok()?;
    match fields.next()? {
        "kB" | "KiB" => value.checked_mul(1024),
        _ => None,
    }
}

fn rss_high_water_bytes() -> Option<u64> {
    kib_field(&fs::read_to_string("/proc/self/status").ok()?, "VmHWM:")
}

// Sample driver-reported process DRM allocations on Linux, when provided by the driver.
// This captures allocation pool use and is a lower bound on the peak between samples.
fn drm_bytes() -> Option<u64> {
    let mut clients = std::collections::BTreeMap::new();
    for entry in fs::read_dir("/proc/self/fdinfo").ok()?.flatten() {
        let Ok(contents) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let Some(id) = contents
            .lines()
            .find_map(|line| line.strip_prefix("drm-client-id:"))
        else {
            continue;
        };
        let vram = kib_field(&contents, "drm-memory-vram:")
            .or_else(|| kib_field(&contents, "drm-total-vram:"));
        let gtt = kib_field(&contents, "drm-memory-gtt:")
            .or_else(|| kib_field(&contents, "drm-total-gtt:"));
        if vram.is_some() || gtt.is_some() {
            let bytes = vram.unwrap_or_default() + gtt.unwrap_or_default();
            clients
                .entry(id.trim().to_owned())
                .and_modify(|previous: &mut u64| *previous = (*previous).max(bytes))
                .or_insert(bytes);
        }
    }
    (!clients.is_empty()).then(|| clients.values().sum())
}

#[test]
#[ignore = "opt-in paired performance measurement"]
fn measure_ppo_bucket_cpu() {
    measure(BurnTrainer::new_cpu, "cpu");
}

#[test]
#[ignore = "opt-in paired performance measurement on WGPU"]
fn measure_ppo_bucket_wgpu() {
    measure(BurnTrainer::new_gpu, "wgpu");
}

#[cfg(feature = "cuda")]
#[test]
#[ignore = "opt-in paired performance measurement on CUDA"]
fn measure_ppo_bucket_cuda() {
    measure(BurnTrainer::new_cuda, "cuda");
}
