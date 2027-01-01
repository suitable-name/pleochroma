//! GPU parity of the cover test of the completion (`gpu` feature, adapter needed).
//!
//! The completion adds a fired sample's traced light only when no record of its position covers
//! the path. The CPU rule is `shade::is_covered` over `ExitRecord::covers`; the GPU twin is
//! `pcc_covered` of `shaders/path_cache/complete.wgsl`, which calls `pcb_covers_hero` of
//! `phase_b.wgsl`. A merged record covers its branch at every wavelength, also with all weights
//! zero; a `PER_BIN` record covers it where the hero lies in its bin; a path that never escaped
//! is covered. This test runs `pcc_covered` on the device over a table of cases and compares each
//! answer with `is_covered` on the same record, hero wavelength and path.
//!
//! The probe is appended to the completion unit here, in the test: the shipped shader is
//! untouched. Each case is one 16-word block of the slab buffer (binding 180): the two position
//! offsets, one 11-word record, the signature word to look for, the hero wavelength as bits and
//! the escaped flag.

use glam::{Vec2, Vec3};

use super::completion_variant;
use crate::{
    optics::raytracer::PathEvents,
    renderer::{
        gpu::{GpuContext, compute, frame::SHADER_SRC, test_support::context_or_skip},
        path_cache::{
            record::{BIN_SHIFT, COMB_LEN, ExitRecord, FLAG_PER_BIN},
            shade::is_covered,
            signature::fold_sig,
        },
    },
};

/// The binding of the probe's output, outside every shipped unit.
const PROBE_BINDING: u32 = 230;

/// The probe's entry point.
const PROBE_ENTRY: &str = "pcc_probe_main";

/// The slab binding of `phase_b.wgsl` (`pcb_words`) the probe fills.
const SLAB_BINDING: u32 = 180;

/// Words of one case block in the slab.
const CASE_WORDS: usize = 16;

/// The probe kernel, appended to the completion unit.
///
/// Invocation `i` reads case `i`: it sets the path signature (`pcc_sig`) to the case's word and
/// asks `pcc_covered` for position 0 of a one-position pixel whose record sits at word 2 of the
/// block. It writes 1 for covered, 0 otherwise.
const PROBE_WGSL: &str = r"
@group(0) @binding(230) var<storage, read_write> pcc_probe_out: array<u32>;

@compute @workgroup_size(64)
fn pcc_probe_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= arrayLength(&pcc_probe_out)) {
        return;
    }
    let base = i * 16u;
    pcc_sig = vec2<u32>(pcb_words[base + 13u], 0u);
    let px = PcbPixel(base, 0u, base + 2u, 0u, 1u);
    let lambda = bitcast<f32>(pcb_words[base + 14u]);
    let escaped = pcb_words[base + 15u] != 0u;
    pcc_probe_out[i] = select(0u, 1u, pcc_covered(px, 0u, lambda, escaped));
}
";

/// One cover question: a record, the path's signature word, the hero wavelength, and whether the
/// path escaped.
struct Case {
    label: String,
    record: ExitRecord,
    path_signature: u32,
    hero: f32,
    escaped: bool,
}

/// The signature word the records of the table carry.
const BRANCH: u32 = 0x1234_5678;

/// A signature word of another branch.
const OTHER_BRANCH: u32 = 0x0BAD_F00D;

fn record(weights: [f32; COMB_LEN], flags: u32) -> ExitRecord {
    ExitRecord::new(Vec3::Z, Vec2::ZERO, weights, flags, BRANCH)
}

/// Hero wavelengths on both sides of every bin edge (bins start at 385 nm and are 50 nm wide), and
/// beyond both ends of the comb.
const HEROES: [f32; 14] = [
    380.0, 385.0, 410.0, 434.9, 435.0, 485.0, 510.0, 560.0, 600.0, 685.0, 735.0, 784.9, 790.0,
    800.0,
];

/// Merged, zero-weight, per-bin (every bin, every hero), other-branch and unescaped cases.
fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    let mut add = |label: String, record: ExitRecord, signature: u32, hero: f32, escaped: bool| {
        cases.push(Case {
            label,
            record,
            path_signature: signature,
            hero,
            escaped,
        });
    };
    for hero in HEROES {
        add(
            format!("merged, hero {hero}"),
            record([0.5; COMB_LEN], 0),
            BRANCH,
            hero,
            true,
        );
        // A comb channel that overflowed is stored as 0: the record still covers its branch.
        add(
            format!("merged with zero weights, hero {hero}"),
            record([0.0; COMB_LEN], 0),
            BRANCH,
            hero,
            true,
        );
        add(
            format!("merged, other branch, hero {hero}"),
            record([0.5; COMB_LEN], 0),
            OTHER_BRANCH,
            hero,
            true,
        );
        add(
            format!("merged, other branch, path never escaped, hero {hero}"),
            record([0.5; COMB_LEN], 0),
            OTHER_BRANCH,
            hero,
            false,
        );
        for bin in 0..COMB_LEN {
            let mut only_bin = [0.0; COMB_LEN];
            only_bin[bin] = 0.25;
            let flags = FLAG_PER_BIN | (u32::try_from(bin).unwrap_or(0) << BIN_SHIFT);
            add(
                format!("per-bin {bin}, hero {hero}"),
                record(only_bin, flags),
                BRANCH,
                hero,
                true,
            );
            add(
                format!("per-bin {bin}, other branch, hero {hero}"),
                record(only_bin, flags),
                OTHER_BRANCH,
                hero,
                true,
            );
        }
    }
    cases
}

/// The slab words of `cases`, one block each.
fn slab_words(cases: &[Case]) -> Vec<u32> {
    let mut words = Vec::with_capacity(cases.len() * CASE_WORDS);
    for case in cases {
        // The offsets of the one position: its records are the range 0 to 1.
        words.extend([0_u32, 1]);
        words.extend(bytemuck::cast::<ExitRecord, [u32; 11]>(case.record));
        words.extend([
            case.path_signature,
            case.hero.to_bits(),
            u32::from(case.escaped),
        ]);
    }
    words
}

/// The CPU answer: `is_covered` on a path with the case's signature, folded as the shader folds
/// it (`pcc_fold_sig` of `(word, 0)` is the word).
fn cpu_covered(case: &Case) -> bool {
    let events = PathEvents {
        escaped_dir: case.escaped.then_some(Vec3::Y),
        signature: [case.path_signature, 0],
        ..PathEvents::default()
    };
    assert_eq!(fold_sig(events.signature), case.path_signature);
    is_covered(&[case.record], case.hero, &events)
}

/// Runs the probe and returns one word per case.
fn run_probe(ctx: &GpuContext, words: &[u32], count: usize) -> Vec<u32> {
    let unit = completion_variant(SHADER_SRC).expect("the shipped unit builds");
    let source = format!("{unit}\n{PROBE_WGSL}");
    let slab = compute::upload(
        &ctx.device,
        "path cache cover probe slab",
        words,
        wgpu::BufferUsages::STORAGE,
    );
    let out = compute::zeroed_buffer::<u32>(
        &ctx.device,
        "path cache cover probe out",
        count,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(&ctx.device, PROBE_ENTRY, &source, PROBE_ENTRY);
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "path cache cover probe bind group",
        &pipeline,
        &[(SLAB_BINDING, &slab), (PROBE_BINDING, &out)],
    );
    let workgroups = u32::try_from(count.div_ceil(64)).expect("the workgroup count fits in u32");
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .expect("the cover probe dispatch finishes");
    ctx.checked_readback(&out, count, "path_cache::cover")
        .expect("the cover probe reads back")
}

/// `pcc_covered` of the completion shader answers as `shade::is_covered` does for
/// a merged record (also with zero weights), a `PER_BIN` record in and out of its bin, a record
/// of another branch and a path that never escaped.
#[test]
fn the_gpu_cover_test_matches_the_cpu_twin() {
    let Some(ctx) = context_or_skip("the_gpu_cover_test_matches_the_cpu_twin") else {
        return;
    };
    let cases = cases();
    let words = slab_words(&cases);
    let gpu = run_probe(&ctx, &words, cases.len());
    assert_eq!(gpu.len(), cases.len());

    let mut covered = 0_usize;
    let mut uncovered = 0_usize;
    let mut wrong = Vec::new();
    for (case, &answer) in cases.iter().zip(&gpu) {
        let cpu = cpu_covered(case);
        if cpu {
            covered += 1;
        } else {
            uncovered += 1;
        }
        if answer != u32::from(cpu) {
            wrong.push(format!(
                "{}: GPU {answer}, CPU {}",
                case.label,
                u32::from(cpu)
            ));
        }
    }
    assert!(
        covered > 0 && uncovered > 0,
        "the table must hold both answers ({covered} covered, {uncovered} not)"
    );
    assert!(
        wrong.is_empty(),
        "{} of {} cases differ, first: {:?}",
        wrong.len(),
        cases.len(),
        &wrong[..wrong.len().min(8)]
    );
}
