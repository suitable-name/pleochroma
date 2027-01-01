//! Zero tray extents and a zero refraction vector: the shipped functions return their finite
//! fallback for them.

use naga::{Expression, MathFunction, Statement};

use super::super::{
    SHADERS,
    module_cache::{checked, visit_statements},
};

const MEGAKERNEL: &str = "spectral_transport.generated.wgsl";

fn megakernel() -> String {
    SHADERS
        .iter()
        .find(|(name, _)| *name == MEGAKERNEL)
        .expect("the megakernel unit")
        .1
        .replace("\r\n", "\n")
}

/// Whether `hg_shadow_exit` of `source` normalises through `normalize_or_zero` only.
fn refraction_is_guarded(source: &str) -> bool {
    let unit = checked(MEGAKERNEL, source, super::super::device_capabilities())
        .unwrap_or_else(|error| panic!("the unit must stay valid: {error}"));
    let module = &unit.0;
    let (_, function) = module
        .functions
        .iter()
        .find(|(_, function)| function.name.as_deref() == Some("hg_shadow_exit"))
        .expect("the unit declares hg_shadow_exit");
    let plain = function.expressions.iter().any(|(_, expression)| {
        matches!(
            expression,
            Expression::Math {
                fun: MathFunction::Normalize,
                ..
            }
        )
    });
    let mut guarded = 0;
    visit_statements(&function.body, &mut |statement| {
        if let Statement::Call {
            function: callee, ..
        } = *statement
        {
            guarded +=
                usize::from(module.functions[callee].name.as_deref() == Some("normalize_or_zero"));
        }
    });
    !plain && guarded == 1
}

/// Fails when the refraction direction of the scattering-point shadow ray is
/// normalised without the zero guard. What the guard returns for zero is the device test's.
#[test]
fn the_shadow_refraction_normalises_through_the_zero_guard() {
    let shipped = megakernel();
    assert!(refraction_is_guarded(&shipped));
    let from = "dir = normalize_or_zero(eta * dir";
    assert_eq!(shipped.matches(from).count(), 1);
    let unguarded = shipped.replacen(from, "dir = normalize(eta * dir", 1);
    assert!(!refraction_is_guarded(&unguarded));
}

#[cfg(all(not(target_arch = "wasm32"), feature = "gpu"))]
mod device {
    use super::megakernel;
    use crate::renderer::{
        buffers::{GpuTransportParams, StudioLight},
        gpu::{
            GpuContext, compute, frame::tray_shadow_source::TRAY_SHADOW_WGSL,
            test_support::context_or_skip,
        },
    };

    /// Runs `entry` of `source` with `bindings` and reads `len` floats of the buffer bound at 91.
    fn run(
        ctx: &GpuContext,
        source: &str,
        entry: &str,
        binding: u32,
        input: &wgpu::Buffer,
        len: usize,
    ) -> Vec<f32> {
        let device = &ctx.device;
        let out = compute::zeroed_buffer::<f32>(
            device,
            entry,
            len,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let pipeline = compute::create_compute_pipeline(device, entry, source, entry);
        let group =
            compute::bind_buffers(device, entry, &pipeline, &[(binding, input), (91, &out)]);
        compute::dispatch_and_wait(device, &ctx.queue, &pipeline, &group, (1, 1, 1))
            .expect("the probe dispatch");
        ctx.checked_readback(&out, len, entry)
            .expect("the probe results")
    }

    const TRAY_PROBE: &str = r"
@group(0) @binding(91) var<storage, read_write> zt_out: array<f32>;

@compute @workgroup_size(1)
fn zt_main() {
    let uv = ts_plane_uv(vec3<f32>(0.5, 1.0, 0.25), vec3<f32>(0.0, -1.0, 0.0));
    zt_out[0] = uv.x;
    zt_out[1] = uv.y;
    zt_out[2] = uv.z;
    zt_out[3] = ts_factor(vec2<f32>(0.5, 0.25), 500.0);
    zt_out[4] = f32(ZT_CELLS.x);
    zt_out[5] = f32(ZT_CELLS.y);
    zt_out[6] = f32(ZT_CELLS.z);
    zt_out[7] = f32(ZT_CELLS.w);
}
";

    /// The lookup functions with a capture of the four cell indices `ts_factor` reads.
    fn tray_source(floor: bool) -> String {
        let prefix = TRAY_SHADOW_WGSL.replace("\r\n", "\n");
        let prefix = prefix
            .split_once("fn ts_environment(")
            .expect("the lookup prefix")
            .0;
        let read = "let t0 = ts_bilinear(";
        assert_eq!(prefix.matches(read).count(), 1);
        let mut source = prefix.replacen(
            read,
            "ZT_CELLS = vec4<u32>(i0, i1, j0, j1);\n    let t0 = ts_bilinear(",
            1,
        );
        if !floor {
            let guard = "let n = max(u32(tray_shadow[2]), 1u);";
            assert_eq!(source.matches(guard).count(), 1);
            source = source.replacen(guard, "let n = u32(tray_shadow[2]);", 1);
        }
        format!(
            "var<private> ZT_CELLS: vec4<u32> = vec4<u32>(0u, 0u, 0u, 0u);\n{source}{TRAY_PROBE}"
        )
    }

    /// Header words and a table of `cells` cells of 20 bands, followed by three cells no
    /// in-bounds lookup reads.
    fn tray_words(side: u8, half_extent: f32, cells: u8) -> Vec<f32> {
        let mut words = vec![0.0_f32; 16];
        words[2] = f32::from(side);
        words[7] = half_extent;
        words[8] = 400.0;
        words[9] = 20.0;
        for cell in 0..cells {
            for band in 0..20_u8 {
                words.push(f32::from(band).mul_add(0.001, f32::from(cell + 1) * 0.1));
            }
        }
        words.extend([9.0; 60]);
        words
    }

    /// Fails when a zero half extent is not refused, or when a zero-sized map
    /// reads any cell but the first.
    #[test]
    fn zero_tray_extents_take_the_fallback_on_the_device() {
        let Some(ctx) = context_or_skip("zero_tray_extents_take_the_fallback_on_the_device") else {
            return;
        };
        let lookup = |floor: bool, words: &[f32]| {
            let input = compute::upload(&ctx.device, "zt_main", words, wgpu::BufferUsages::STORAGE);
            run(&ctx, &tray_source(floor), "zt_main", 190, &input, 8)
        };
        // Live control: uv (0.5, 0.25) of a 2x2 map lies between cells 1 and 3 at band 5
        // (500 nm), a quarter and three quarters: 0.205 / 4 + 0.405 * 3 / 4.
        let live = lookup(true, &tray_words(2, 1.0, 4));
        assert_eq!(&live[..3], &[0.5, 0.25, 1.0]);
        assert!((live[3] - 0.355).abs() < 1e-6, "{live:?}");
        assert_eq!(&live[4..], &[1.0, 1.0, 0.0, 1.0]);

        let flat = lookup(true, &tray_words(2, 0.0, 4));
        assert_eq!(&flat[..3], &[0.0, 0.0, 0.0], "a zero half extent");

        let empty = tray_words(0, 1.0, 1);
        let guarded = lookup(true, &empty);
        assert!((guarded[3] - 0.105).abs() < 1e-6, "{guarded:?}");
        assert_eq!(&guarded[4..], &[0.0; 4], "a zero-sized map reads cell 0");
        let unguarded = lookup(false, &empty);
        assert_ne!(&unguarded[4..], &[0.0; 4], "the capture misses the floor");
        crate::renderer::gpu::test_support::report_signoff_reached();
    }

    const NEE_PROBE: &str = r"
var<private> ZN_NORMAL: vec3<f32> = vec3<f32>(0.0, 0.0, 0.0);
@group(0) @binding(91) var<storage, read_write> zn_out: array<f32>;

fn zn_hit() -> HitInfo {
    var hit = HitInfo();
    hit.hit = true;
    hit.t = 1.0;
    hit.normal = ZN_NORMAL;
    return hit;
}

fn zn_record(at: u32, exit: HgExit) {
    zn_out[at] = select(0.0, 1.0, exit.ok);
    zn_out[at + 1u] = f32(exit.crossings);
    zn_out[at + 2u] = exit.dir.x;
    zn_out[at + 3u] = exit.dir.y;
    zn_out[at + 4u] = exit.dir.z;
}

@compute @workgroup_size(1)
fn zn_main() {
    // A surface without a normal and no direction: the refraction vector is zero.
    zn_record(0u, hg_shadow_exit(vec3<f32>(0.0), vec3<f32>(0.0), 0.5, 4u));
    ZN_NORMAL = vec3<f32>(0.0, 0.0, 1.0);
    zn_record(5u, hg_shadow_exit(vec3<f32>(0.0), vec3<f32>(0.6, 0.0, 0.8), 1.5, 4u));
}
";

    /// The megakernel with the geometry query and the finish test of `hg_shadow_exit` answered
    /// by the probe, so that the refraction can be given any surface.
    fn nee_source() -> String {
        let unit = megakernel();
        let (head, tail) = unit
            .split_once("fn hg_shadow_exit(")
            .expect("the unit declares hg_shadow_exit");
        let end = tail.find("\nfn ").expect("a function follows");
        let (body, rest) = tail.split_at(end);
        assert_eq!(body.matches("intersect_ray(origin, dir)").count(), 2);
        assert_eq!(
            body.matches("hg_crossing_polished(hit, point, dir)")
                .count(),
            1
        );
        let body = body
            .replace("intersect_ray(origin, dir)", "zn_hit()")
            .replace("hg_crossing_polished(hit, point, dir)", "true");
        format!("{head}fn hg_shadow_exit({body}{rest}\n{NEE_PROBE}")
    }

    /// Fails when a zero refraction vector does not come back as zero; the live
    /// surface shows that the refraction ran.
    #[test]
    fn a_zero_refraction_vector_stays_zero_on_the_device() {
        let Some(ctx) = context_or_skip("a_zero_refraction_vector_stays_zero_on_the_device") else {
            return;
        };
        let params = GpuTransportParams::new(0, 1, 0, 0, 0.0, StudioLight::NONE, [1.0; 3]);
        let params = compute::upload(
            &ctx.device,
            "zn_main",
            &[params],
            wgpu::BufferUsages::UNIFORM,
        );
        let out = run(&ctx, &nee_source(), "zn_main", 1, &params, 10);
        assert_eq!(&out[..5], &[1.0, 1.0, 0.0, 0.0, 0.0], "the zero vector");
        // Snell at the far side: the tangential part times 1.5, the rest of unit length.
        assert_eq!(&out[5..7], &[1.0, 1.0]);
        let expected = [0.9_f32, 0.0, 0.19_f32.sqrt()];
        for (got, want) in out[7..].iter().zip(expected) {
            assert!((got - want).abs() < 1e-6, "{:?} vs {expected:?}", &out[7..]);
        }
        crate::renderer::gpu::test_support::report_signoff_reached();
    }
}
