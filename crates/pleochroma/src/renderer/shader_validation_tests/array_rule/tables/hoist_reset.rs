//! A private table keeps its contents, so a hoist that does not compute one of the four
//! `HOIST_*` tables resets it, in that part's own disabled branch.

use super::super::super::perf_pins::body;

const FINALIZE: &str =
    include_str!("../../../shaders/transport_bounce/09_finalize_and_ray_gen.wgsl");

/// The contents of the brace block that `header` (ending in its `{`) opens in the squashed
/// `text`, and the text after its closing brace.
fn block_after<'a>(text: &'a str, header: &str) -> (&'a str, &'a str) {
    assert_eq!(text.matches(header).count(), 1, "`{header}` in {text}");
    let start = text.find(header).expect("counted above") + header.len();
    block_body(&text[start..], header)
}

/// The contents of the brace block already open at the start of `inside`, and the text after its
/// closing brace. `header` names the block in the failure message.
fn block_body<'a>(inside: &'a str, header: &str) -> (&'a str, &'a str) {
    let mut depth = 1_usize;
    for (at, c) in inside.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return (&inside[..at], &inside[at + 1..]);
                }
            }
            _ => {}
        }
    }
    panic!("`{header}` is not closed");
}

/// Fails when any of the four tables is not reset over all eight lanes in the
/// disabled branch of its own condition. Runs without an adapter.
#[test]
fn every_hoisted_table_is_reset_in_its_own_disabled_branch() {
    let hoist: String = body(FINALIZE, "transport_hoist_ray_constants")
        .split_whitespace()
        .collect();
    for (table, condition) in [
        ("HOIST_N_O", "(parts&HOIST_INDICES)!=0u"),
        ("HOIST_ALPHA_O", "(parts&HOIST_ALPHAS)!=0u"),
        ("HOIST_ALPHA_E", "(parts&HOIST_ALPHAS)!=0u"),
        ("HOIST_ALPHA_BETA", "is_biaxial&&(parts&HOIST_ALPHAS)!=0u"),
    ] {
        let (_, after) = block_after(&hoist, &format!("if({condition}){{"));
        let otherwise = after
            .strip_prefix("else{")
            .unwrap_or_else(|| panic!("{table}: the test has no else"));
        let (disabled, _) = block_body(otherwise, "else{");
        let (lanes, _) = block_after(disabled, "for(vark:u32=0u;k<8u;k=k+1u){");
        let reset = format!("{table}[k]=0.0;");
        assert!(
            lanes.contains(&reset),
            "{table} is not reset in `{condition}`"
        );
        assert_eq!(hoist.matches(&reset).count(), 1, "{table} is reset twice");
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "gpu"))]
mod probe {
    //! The production hoist run on a device, over tables filled beforehand.

    use crate::{
        optics::{
            GemMaterial,
            absorption::{AbsorptionBand, AbsorptionTensor},
            dispersion::DispersionModel,
            raytracer::spectral_absorption,
        },
        renderer::{
            buffers::{GpuGemMaterial, GpuTransportParams, StudioLight},
            gpu::{GpuContext, compute, frame::SHADER_SRC, test_support::context_or_skip},
        },
    };

    const ENTRY: &str = "hr_main";
    /// Four tables of eight lanes.
    const BLOCK: usize = 32;
    /// The `parts` mask of the last hoist each recorded block follows.
    const PARTS: [u32; 5] = [3, 1, 2, 0, 0];
    const TABLES: [&str; 4] = [
        "HOIST_N_O",
        "HOIST_ALPHA_O",
        "HOIST_ALPHA_E",
        "HOIST_ALPHA_BETA",
    ];

    const PROBE: &str = r"
@group(0) @binding(91) var<storage, read_write> hr_out: array<f32>;

fn hr_prefill() {
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        HOIST_N_O[k] = 900.0 + f32(k);
        HOIST_ALPHA_O[k] = 910.0 + f32(k);
        HOIST_ALPHA_E[k] = 920.0 + f32(k);
        HOIST_ALPHA_BETA[k] = 930.0 + f32(k);
    }
}

fn hr_record(block: u32) {
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        let at = block * 32u + k;
        hr_out[at] = HOIST_N_O[k];
        hr_out[at + 8u] = HOIST_ALPHA_O[k];
        hr_out[at + 16u] = HOIST_ALPHA_E[k];
        hr_out[at + 24u] = HOIST_ALPHA_BETA[k];
    }
}

@compute @workgroup_size(1)
fn hr_main() {
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        RAY_LAMBDAS[k] = 440.0 + 30.0 * f32(k);
    }
    hr_prefill();
    _ = transport_hoist_ray_constants(HOIST_ALL);
    hr_record(0u);
    hr_prefill();
    _ = transport_hoist_ray_constants(HOIST_INDICES);
    hr_record(1u);
    hr_prefill();
    _ = transport_hoist_ray_constants(HOIST_ALPHAS);
    hr_record(2u);
    hr_prefill();
    _ = transport_hoist_ray_constants(0u);
    hr_record(3u);
    // Two successive hoists of one invocation, nothing written in between.
    _ = transport_hoist_ray_constants(HOIST_ALL);
    _ = transport_hoist_ray_constants(0u);
    hr_record(4u);
}
";

    /// A built-in material over one Cauchy curve: every principal index is that curve plus a
    /// constant offset. Ruby's own extraordinary curve lies above it, out of order for a
    /// negative stone, so the encoder would refuse the pair.
    fn host(name: &str) -> GemMaterial {
        let mut host = GemMaterial::by_name(name).expect("a built-in material");
        host.dispersion = DispersionModel::Cauchy {
            a: 1.65,
            b: 0.02,
            c: 0.0,
        };
        host.biaxial_principal_dispersion = None;
        host.uniaxial_extraordinary_dispersion = None;
        host
    }

    /// A biaxial stone with a band set for its middle ray, one without, and a uniaxial stone.
    fn hosts() -> [(&'static str, GemMaterial, bool); 3] {
        let ordinary = || vec![AbsorptionBand::new(525.0, 170.0, 0.24)];
        let middle = vec![AbsorptionBand::new(450.0, 220.0, 0.52)];
        let extraordinary = || vec![AbsorptionBand::new(580.0, 160.0, 0.77)];
        let mut three_sets = host("Tanzanite");
        // `beta - alpha`: within Tanzanite's `gamma - alpha` of 0.009 (the encoder refuses more)
        // and below half of it, as a biaxial-positive stone has it.
        three_sets.biaxial_delta_beta_alpha = Some(0.004);
        let mut two_sets = three_sets.clone();
        three_sets.absorption = AbsorptionTensor::biaxial(ordinary(), middle, extraordinary());
        two_sets.absorption = AbsorptionTensor::uniaxial(ordinary(), extraordinary());
        let mut uniaxial = host("Ruby");
        uniaxial.absorption = AbsorptionTensor::uniaxial(ordinary(), extraordinary());
        [
            ("biaxial, three band sets", three_sets, true),
            ("biaxial, two band sets", two_sets, true),
            ("uniaxial", uniaxial, false),
        ]
    }

    fn run(ctx: &GpuContext, source: &str, host: &GemMaterial) -> Vec<f32> {
        let device = &ctx.device;
        let params = GpuTransportParams::new(0, 1, 0, 0, 0.0, StudioLight::NONE, [1.0; 3]);
        let params = compute::upload(device, ENTRY, &[params], wgpu::BufferUsages::UNIFORM);
        let material = GpuGemMaterial::try_encode(host).expect("GPU material encoding");
        let material = compute::upload(device, ENTRY, &[material], wgpu::BufferUsages::STORAGE);
        let len = BLOCK * PARTS.len();
        let out = compute::zeroed_buffer::<f32>(
            device,
            ENTRY,
            len,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let source = format!("{source}\n{PROBE}");
        let pipeline = compute::create_compute_pipeline(device, ENTRY, &source, ENTRY);
        let group = compute::bind_buffers(
            device,
            ENTRY,
            &pipeline,
            &[(1, &params), (2, &material), (91, &out)],
        );
        compute::dispatch_and_wait(device, &ctx.queue, &pipeline, &group, (1, 1, 1))
            .expect("the hoist probe dispatch");
        ctx.checked_readback(&out, len, ENTRY)
            .expect("the hoist probe results")
    }

    /// The first lane that holds neither the hoisted value of an asked part nor the reset 0.
    fn check(out: &[f32], host: &GemMaterial, biaxial: bool) -> Result<(), String> {
        assert_eq!(out.len(), BLOCK * PARTS.len());
        for (block, (values, parts)) in out.as_chunks::<BLOCK>().0.iter().zip(PARTS).enumerate() {
            let indices = parts & 1 != 0;
            let alphas = parts & 2 != 0;
            for (table, lanes) in TABLES.into_iter().zip(values.as_chunks::<8>().0) {
                for (k, &value) in (0_u8..8).zip(lanes) {
                    let lambda = f32::from(k).mul_add(30.0, 440.0);
                    let tensor = &host.absorption;
                    let o = spectral_absorption(&tensor.o_ray, lambda);
                    let expected = match table {
                        "HOIST_N_O" => indices.then(|| host.dispersion.evaluate(lambda)),
                        "HOIST_ALPHA_O" => alphas.then_some(o),
                        "HOIST_ALPHA_E" => {
                            alphas.then(|| spectral_absorption(&tensor.e_ray, lambda))
                        }
                        _ => (alphas && biaxial).then(|| {
                            tensor
                                .beta_ray
                                .as_ref()
                                .map_or(o, |bands| spectral_absorption(bands, lambda))
                        }),
                    };
                    let holds = expected.map_or_else(
                        || value.to_bits() == 0,
                        |want| want > 0.0 && (value - want).abs() <= 1e-4f32.mul_add(want, 1e-6),
                    );
                    if !holds {
                        return Err(format!(
                            "{table} block {block} lane {k}: {value}, expected {expected:?}"
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Fails when a disabled part keeps an earlier value in any lane of any
    /// table. The broken copies of the shipped unit show that the check sees each fault.
    #[test]
    fn a_disabled_part_clears_all_eight_lanes_of_its_tables_on_the_device() {
        let Some(ctx) =
            context_or_skip("a_disabled_part_clears_all_eight_lanes_of_its_tables_on_the_device")
        else {
            return;
        };
        for (name, host, biaxial) in hosts() {
            let out = run(&ctx, SHADER_SRC, &host);
            check(&out, &host, biaxial).unwrap_or_else(|error| panic!("{name}: {error}"));
        }

        let [(_, host, biaxial), ..] = hosts();
        let studio = "let studio_key_dir = studio_rig_key_dir(";
        let outside = format!(
            "for (var k: u32 = 0u; k < 8u; k = k + 1u) {{ HOIST_ALPHA_E[k] = 0.0; }}\n    {studio}"
        );
        for (from, to, fault) in [
            (
                "HOIST_ALPHA_E[k] = 0.0;",
                "",
                "HOIST_ALPHA_E block 1 lane 0",
            ),
            (
                "HOIST_ALPHA_BETA[k] = 0.0;",
                "",
                "HOIST_ALPHA_BETA block 1 lane 0",
            ),
            (studio, outside.as_str(), "HOIST_ALPHA_E block 0 lane 0"),
            (
                "HOIST_ALPHA_BETA[k] = 0.0;",
                "if (k < 7u) { HOIST_ALPHA_BETA[k] = 0.0; }",
                "HOIST_ALPHA_BETA block 1 lane 7",
            ),
        ] {
            assert_eq!(SHADER_SRC.matches(from).count(), 1, "{from}");
            let broken = SHADER_SRC.replacen(from, to, 1);
            let error = check(&run(&ctx, &broken, &host), &host, biaxial)
                .expect_err("the broken hoist passes");
            assert!(error.starts_with(fault), "{fault}: {error}");
        }
        crate::renderer::gpu::test_support::report_signoff_reached();
    }
}
