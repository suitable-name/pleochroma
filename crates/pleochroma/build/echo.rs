//! The struct-layout echo units: each echo shader gets the structs it echoes from the files the
//! production kernels declare them in.

use super::zoning::with_zone_table_field;

/// The declaration of `struct name { .. }` in `text` (the text of `shaders/file`): from its
/// `struct` line to the closing brace at the start of a line.
///
/// Panics when the struct is absent, so a rename in a production file fails the build instead
/// of leaving an echo unit without it.
fn struct_decl(text: &str, file: &str, name: &str) -> String {
    let padded = format!("\n{text}");
    let header = format!("\nstruct {name} {{\n");
    let start = padded
        .find(&header)
        .unwrap_or_else(|| panic!("shaders/{file} declares no `struct {name}`"))
        + 1;
    let end = padded[start..].find("\n}\n").unwrap_or_else(|| {
        panic!("shaders/{file}: `struct {name}` has no closing brace at the start of a line")
    }) + start
        + 3;
    padded[start..end].to_owned()
}

/// `decl` with its struct renamed from `from` to `to`.
fn renamed_struct(decl: &str, from: &str, to: &str) -> String {
    decl.replacen(&format!("struct {from} {{"), &format!("struct {to} {{"), 1)
}

/// The structs the phase 1 and phase 2 layout echoes declare beyond the transport structs, each
/// taken from the file that declares it (`read` reads a file under `shaders/`).
fn echo_phase_structs(read: &dyn Fn(&str) -> String) -> (String, String) {
    let camera_file = "transport_bounce/07_camera_and_mode_selection.wgsl";
    let wavefront_file = "wavefront_transport.wgsl";
    let physics_05 = "transport_physics/05_nee_env_sampling.wgsl";
    let camera = read(camera_file);
    let reduce = read("reduce_xyz.wgsl");
    let wavefront = read(wavefront_file);
    let nee = read(physics_05);
    // `GpuRay` is the megakernel's `RayGen`: the origin and direction of the rays it generates.
    let phase1 = format!(
        "{}\n",
        renamed_struct(
            &struct_decl(&camera, camera_file, "RayGen"),
            "RayGen",
            "GpuRay",
        ),
    );
    let phase2 = format!(
        "{}\n{}\n{}\n{}\n",
        struct_decl(&reduce, "reduce_xyz.wgsl", "GpuReduceParams"),
        renamed_struct(
            &struct_decl(&wavefront, wavefront_file, "WavefrontParams"),
            "WavefrontParams",
            "GpuWavefrontParams",
        ),
        renamed_struct(
            &struct_decl(&nee, physics_05, "HdrEnvDims"),
            "HdrEnvDims",
            "GpuHdrEnvDims",
        ),
        struct_decl(&nee, physics_05, "GpuDistDims"),
    );
    (phase1, phase2)
}

/// Builds the struct-layout echo units under `$OUT_DIR` (`layout_echo`, `phase1_layout_echo`,
/// `phase2_layout_echo`, `zone_table_echo` and `zone_kernel_echo`, each as `<name>.generated.wgsl`).
///
/// # Panics
///
/// When a shader file lacks the `@group(0) @binding(0)` anchor or a struct the echo copies.
///
/// The echo shaders under `shaders/` hold only their bindings and entry points. Every struct they
/// echo is taken from the file the production kernels declare it in, so a field that moves, is
/// renamed or is added there changes the echo with it. The material is the zoned
/// `GpuGemMaterial` ([`with_zone_table_field`]) that every transport unit declares. Two echo
/// structs carry a name that the production struct lacks: `GpuHdrEnvDims` (`HdrEnvDims`),
/// `GpuWavefrontParams` (`WavefrontParams`) and `GpuRay` (`RayGen`) are renamed on the way in.
pub fn generate_echo_shaders(read: &dyn Fn(&str) -> String, emit: &mut dyn FnMut(&str, String)) {
    // A checkout may hold the shader files with either line ending; `struct_decl` matches whole
    // lines, so every file is read with `\n` endings.
    let read = |rel: &str| read(rel).replace("\r\n", "\n");
    let physics_03 = "transport_physics/03_dispersion_absorption_frosted.wgsl";
    let scene_file = "transport_bounce/02_scene_bindings.wgsl";
    let band = struct_decl(&read(physics_03), physics_03, "AbsorptionBand");
    let zone_table = read("zoning/01_zone_table.wgsl");
    let scene = read(scene_file);
    // Everything before the first binding is a struct declaration.
    let (scene_structs, _) = scene
        .split_once("@group(0) @binding(0)")
        .unwrap_or_else(|| panic!("shaders/{scene_file} has no `@group(0) @binding(0)` anchor"));
    let scene_structs = with_zone_table_field(scene_structs);
    // Every struct the transport kernels declare, plus the zone table and the band they hold.
    let material = format!("{band}\n{zone_table}\n{scene_structs}\n");
    let (phase1_structs, phase2_structs) = echo_phase_structs(&read);
    let zone_kernel = read("zoning/02_zone_kernel.wgsl");

    let units: [(&str, String, &str); 5] = [
        (
            "layout_echo",
            format!("{material}\n{}", read("layout_echo.wgsl")),
            "the transport struct declarations + shaders/layout_echo.wgsl",
        ),
        (
            "phase1_layout_echo",
            format!(
                "{material}\n{phase1_structs}\n{}",
                read("phase1_layout_echo.wgsl")
            ),
            "the transport struct declarations + the `RayGen` struct of \
             transport_bounce/07_camera_and_mode_selection.wgsl + shaders/phase1_layout_echo.wgsl",
        ),
        (
            "phase2_layout_echo",
            format!(
                "{material}\n{phase2_structs}\n{}",
                read("phase2_layout_echo.wgsl")
            ),
            "the transport struct declarations + reduce_xyz.wgsl, wavefront_transport.wgsl and \
             transport_physics/05 structs + shaders/phase2_layout_echo.wgsl",
        ),
        (
            "zone_table_echo",
            format!(
                "{band}\n{zone_table}\n{}",
                read("zoning/zone_table_echo.wgsl")
            ),
            "shaders/zoning/01_zone_table.wgsl + shaders/zoning/zone_table_echo.wgsl",
        ),
        (
            "zone_kernel_echo",
            format!(
                "{band}\n{zone_table}\n{zone_kernel}\n{}",
                read("zoning/zone_kernel_echo.wgsl")
            ),
            "shaders/zoning/01_zone_table.wgsl + 02_zone_kernel.wgsl + \
             shaders/zoning/zone_kernel_echo.wgsl",
        ),
    ];
    for (name, body, sources) in units {
        let out_name = format!("{name}.generated.wgsl");
        let generated = format!(
            "// GENERATED by build.rs: {sources}.\n\
             // Do not edit this file -- edit the sources above instead.\n\n{body}"
        );
        emit(&out_name, generated);
    }
}
