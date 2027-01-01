//! Analytic ray intersections through synthetic boxes and cutters.
use super::tools;
use cudarc::{
    driver::{CudaContext, CudaFunction, CudaStream, LaunchConfig, PushKernelArg},
    nvrtc::{CompileOptions, compile_ptx_with_opts},
};
use pleochroma::geometry::tool::ToolPrimitive;
use std::sync::Arc;

const PROBE: &str = r#"
extern "C" __global__ void probe_hit(const float* planes,const float* tools,int nt,
 const float* ray,float* result){
 V origin=loadv(ray),dir=loadv(ray+3);
 Hit hit=nt==0?intersect<false>(planes,6,tools,nt,origin,dir,ray[6])
              :intersect<true>(planes,6,tools,nt,origin,dir,ray[6]);
 result[0]=hit.found?1:0;result[1]=hit.t;result[2]=(float)hit.facet;
 result[3]=hit.normal.x;result[4]=hit.normal.y;result[5]=hit.normal.z;
}
"#;

struct Probe {
    stream: Arc<CudaStream>,
    kernel: CudaFunction,
}

impl Probe {
    fn new() -> Self {
        let context = CudaContext::new(0).expect("CUDA context");
        use cudarc::driver::sys::CUdevice_attribute_enum::{
            CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MAJOR,
            CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MINOR,
        };
        let major = context
            .attribute(CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MAJOR)
            .expect("CUDA major");
        let minor = context
            .attribute(CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MINOR)
            .expect("CUDA minor");
        let source = [
            include_str!("math.cuh"),
            include_str!("geometry.cuh"),
            PROBE,
        ]
        .join("\n");
        let ptx = compile_ptx_with_opts(
            source,
            CompileOptions {
                ftz: Some(false),
                fmad: Some(false),
                options: vec![
                    format!("--gpu-architecture=compute_{major}{minor}"),
                    "--std=c++17".into(),
                ],
                ..CompileOptions::default()
            },
        )
        .expect("compile intersection probe");
        let module = context.load_module(ptx).expect("load intersection module");
        Self {
            stream: context.default_stream(),
            kernel: module
                .load_function("probe_hit")
                .expect("load intersection probe"),
        }
    }

    fn trace(&self, solids: &[ToolPrimitive], origin: [f32; 3], dy: f32, scale: f32) -> Vec<f32> {
        let planes = [
            1.0, 0.0, 0.0, -scale, -1.0, 0.0, 0.0, -scale, 0.0, 1.0, 0.0, -scale, 0.0, -1.0, 0.0,
            -scale, 0.0, 0.0, 1.0, -scale, 0.0, 0.0, -1.0, -scale,
        ];
        let planes = self.stream.clone_htod(&planes).expect("upload planes");
        let packed = self
            .stream
            .clone_htod(&tools::pack(solids))
            .expect("upload tools");
        let ray = [origin[0], origin[1], origin[2], 0.0, dy, 0.0, scale];
        let ray = self.stream.clone_htod(&ray).expect("upload ray");
        let count = i32::try_from(solids.len()).unwrap();
        let mut output = self.stream.alloc_zeros::<f32>(6).expect("probe output");
        let mut launch = self.stream.launch_builder(&self.kernel);
        launch
            .arg(&planes)
            .arg(&packed)
            .arg(&count)
            .arg(&ray)
            .arg(&mut output);
        // SAFETY: the inputs hold six planes, the advertised tool count, and one ray.
        unsafe {
            launch.launch(LaunchConfig {
                grid_dim: (1, 1, 1),
                block_dim: (1, 1, 1),
                shared_mem_bytes: 0,
            })
        }
        .expect("intersect ray");
        self.stream.clone_dtoh(&output).expect("read intersection")
    }
}

fn cylinder(y: f32, half_length: f32) -> ToolPrimitive {
    ToolPrimitive {
        kind: 1,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [0.0, y, 0.0, 0.3],
        axis: [0.0, 1.0, 0.0, half_length],
        profile: [0.0; 4],
        sweep_dir: [1.0, 0.0, 0.0, 0.0],
    }
}

fn face(hit: &[f32], t: f32, facet: usize, normal_y: f32) {
    assert_eq!(hit[0].to_bits(), 1.0_f32.to_bits());
    assert!((hit[1] - t).abs() <= 2.0 * f32::EPSILON * t);
    assert_eq!(hit[2] as usize, facet);
    assert_eq!(hit[4].to_bits(), normal_y.to_bits());
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn coincident_carving_resolves_net_occupancy_and_keeps_thin_intervals() {
    let probe = Probe::new();
    let top = [0.063, 2.5, 0.063];
    let flush = cylinder(0.75, 0.25);
    face(&probe.trace(&[flush], top, -1.0, 1.0), 2.0, 6, 1.0);
    face(&probe.trace(&[flush, flush], top, -1.0, 1.0), 2.0, 6, 1.0);
    let touch = cylinder(0.25, 0.25);
    let overlap = cylinder(0.375, 0.375);
    for lower in [touch, overlap] {
        face(&probe.trace(&[flush, lower], top, -1.0, 1.0), 2.5, 7, 1.0);
        face(&probe.trace(&[lower, flush], top, -1.0, 1.0), 2.5, 6, 1.0);
    }
    let hole = cylinder(0.0, 1.25);
    assert_eq!(
        probe.trace(&[hole], top, -1.0, 1.0)[0].to_bits(),
        0.0_f32.to_bits()
    );
    assert_eq!(
        probe.trace(&[hole], [0.063, -2.5, 0.063], 1.0, 1.0)[0].to_bits(),
        0.0_f32.to_bits()
    );
    face(
        &probe.trace(&[flush], [0.063, -2.5, 0.063], 1.0, 1.0),
        1.5,
        3,
        -1.0,
    );
    face(
        &probe.trace(&[flush], [0.063, 0.0, 0.063], 1.0, 1.0),
        0.5,
        6,
        1.0,
    );
    let thin = cylinder(0.0, f32::from_bits(1.0_f32.to_bits() - 1));
    let carved = probe.trace(&[thin], [0.063, 1.75, 0.063], -1.0, 1.0);
    face(&carved, 0.75, 2, 1.0);
    let tangent = ToolPrimitive {
        kind: 0,
        origin: [0.3, 0.8, 0.0, 0.3],
        ..flush
    };
    face(
        &probe.trace(&[tangent], [0.0, 2.5, 0.0], -1.0, 1.0),
        1.5,
        2,
        1.0,
    );
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn intersection_distances_and_normals_scale_for_entry_and_inside_rays() {
    let probe = Probe::new();
    for scale in [
        1.0e-6,
        2.0_f32.powi(-30),
        2.0_f32.powi(-10),
        1.0,
        2.0_f32.powi(20),
    ] {
        let outside = [0.063 * scale, 2.5 * scale, 0.063 * scale];
        face(&probe.trace(&[], outside, -1.0, scale), 1.5 * scale, 2, 1.0);
        face(&probe.trace(&[], [0.0; 3], -1.0, scale), scale, 3, -1.0);
        let mut flush = cylinder(0.75 * scale, 0.25 * scale);
        flush.origin[3] *= scale;
        face(
            &probe.trace(&[flush], outside, -1.0, scale),
            2.0 * scale,
            6,
            1.0,
        );
    }
}
