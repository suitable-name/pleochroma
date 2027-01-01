// Test-only entrypoint appended to the ordinary generated transport function module.
struct CrystalOracleCase {
    k_inside: vec4<f32>,
    s_second: vec4<f32>,
    n_ordinary: vec4<f32>,
    normal: vec4<f32>,
    a0: vec4<f32>,
    a1: vec4<f32>,
    a2: vec4<f32>,
    stokes: vec4<f32>,
}

@group(0) @binding(90) var<storage, read> crystal_cases: array<CrystalOracleCase>;
@group(0) @binding(91) var<storage, read_write> crystal_out: array<vec4<f32>>;

@compute @workgroup_size(64)
fn crystal_boundary_oracle_main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= arrayLength(&crystal_cases)) {
        return;
    }
    let test = crystal_cases[id.x];
    let axes = mat3x3<f32>(test.a0.xyz, test.a1.xyz, test.a2.xyz);
    let z = -normalize(test.normal.xyz);
    let x = normalize(cross(test.s_second.xyz, z));
    let frame = mat3x3<f32>(x, cross(z, x), z);
    let b = crystal_boundary(normalize(test.k_inside.xyz), frame, test.n_ordinary.xyz, axes,
        test.k_inside.w != 0.0, test.s_second.w != 0.0, test.n_ordinary.w != 0.0, vec3<f32>(0.0));
    let air = crystal_stokes(b.air, test.stokes, b.single_input);
    let a = crystal_stokes(b.first, test.stokes, b.single_input);
    let c = crystal_stokes(b.second, test.stokes, b.single_input);
    crystal_out[2u * id.x] = vec4<f32>(air.x, a.x, c.x, air.z);
    crystal_out[2u * id.x + 1u] = select(vec4<f32>(0.0), vec4<f32>(1.0), vec4<bool>(b.outcome == CRYSTAL_SOLVED, b.air.valid, b.first.valid, b.second.valid));
}
