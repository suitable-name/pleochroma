//! Doc and comment wording pins: doc links that
//! do not resolve (a `Self::` outside an impl, a link from a public item to a private one) and
//! comments that narrate history ("as before", the date of a run) instead of describing the
//! present.

use std::{
    fs,
    path::{Path, PathBuf},
};

mod former_state;

const RENDERER: &str = "src/renderer";

fn read(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The contiguous `///` block directly above the line that starts with `signature`, attribute
/// lines skipped.
fn doc_block(source: &str, signature: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.trim_start().starts_with(signature))
        .unwrap_or_else(|| panic!("no line starts with `{signature}`"));
    let mut block = Vec::new();
    for line in lines[..at].iter().rev() {
        let line = line.trim();
        if line.starts_with("///") {
            block.push(line);
        } else if !line.starts_with("#[") && !line.starts_with(")]") {
            break;
        }
    }
    block.reverse();
    block.join("\n")
}

/// The doc text above the line that starts with `signature`: the `///` lines without their
/// marker, joined with single spaces, so a sentence can span wrapped lines.
fn doc_text(source: &str, signature: &str) -> String {
    doc_block(source, signature)
        .lines()
        .map(|line| line.strip_prefix("///").unwrap_or(line).trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The source text from the first occurrence of `start` up to the first occurrence of `end`
/// after it. Panics with the marker when either is missing.
fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let from = source
        .find(start)
        .unwrap_or_else(|| panic!("`{start}` not found"));
    let rest = &source[from..];
    let to = rest[start.len()..]
        .find(end)
        .unwrap_or_else(|| panic!("`{end}` not found after `{start}`"));
    &rest[..start.len() + to]
}

/// A pin reads the doc block of the item it names; a sentence on another item of
/// the same file is not found, and a sentence wrapped over two doc lines is.
#[test]
fn doc_text_reads_only_the_block_of_the_named_item() {
    const SAMPLE: &str = "/// First sentence that wraps\n/// over two lines.\n#[must_use]\nfn first() {}\n\n/// Only the second item says this.\nfn second() {}\n";
    assert_eq!(
        doc_text(SAMPLE, "fn first("),
        "First sentence that wraps over two lines."
    );
    assert!(!doc_text(SAMPLE, "fn first(").contains("Only the second item"));
    assert_eq!(
        doc_text(SAMPLE, "fn second("),
        "Only the second item says this."
    );
    assert!(std::panic::catch_unwind(|| doc_text(SAMPLE, "fn third(")).is_err());
}

/// The doc of `WAVEFRONT_BOUNCE_TOTAL_BUFFERS` links
/// `GpuContext::acquire_async` by its type and does not link the private
/// `wavefront_bounce_bind_group`.
#[test]
fn the_wavefront_buffer_count_doc_has_no_unresolved_link() {
    let source = read(&format!("{RENDERER}/gpu/context.rs"));
    let doc = doc_block(&source, "pub const WAVEFRONT_BOUNCE_TOTAL_BUFFERS");
    assert!(
        !doc.contains("[`Self::"),
        "a `Self::` link outside an impl: {doc}"
    );
    assert!(doc.contains("[`GpuContext::acquire_async`]"), "{doc}");
    assert!(
        !doc.contains("[`super::frame::wavefront_bounce_bind_group`]"),
        "link to a private function: {doc}"
    );
    assert!(doc.contains("`wavefront_bounce_bind_group`"), "{doc}");
}

/// The doc of the public `cpu_accumulate` does not link the private
/// `cpu_trace_range`.
#[test]
fn public_hybrid_docs_do_not_link_the_private_trace_range() {
    let source = read(&format!("{RENDERER}/gpu/hybrid.rs"));
    let signature = "pub fn cpu_accumulate(";
    let doc = doc_block(&source, signature);
    assert!(!doc.is_empty(), "{signature} has no doc");
    assert!(
        !doc.contains("[`cpu_trace_range`]"),
        "{signature} links a private function: {doc}"
    );
}

/// The doc of `trace_live_tiles_surface_cached` says how the other pixels are traced
/// (as `trace_live_tiles_surface` traces them), not "as before".
#[test]
fn the_cached_tile_trace_doc_names_what_it_traces_like() {
    let source = read(&format!("{RENDERER}/cpu_frame.rs"));
    let doc = doc_block(&source, "pub fn trace_live_tiles_surface_cached(").replace("\n///", "");
    assert!(!doc.contains("as before"), "{doc}");
    assert!(doc.contains("every other pixel is traced as"), "{doc}");
}

/// No comment of the shade residual tests names a run date; the comb-wavelength rule is stated
/// in the present.
#[test]
fn test_comments_do_not_narrate_a_dated_run() {
    for file in [
        "tests_shade_residual.rs",
        "tests_shade_residual/diagnosis.rs",
        "tests_shade_residual/paired.rs",
        "tests_shade_residual/report.rs",
        "tests_shade_residual/scan.rs",
    ] {
        let shade = read(&format!("{RENDERER}/path_cache/{file}"));
        assert!(shade.len() > 200, "{file} was not scanned");
        assert!(!shade.contains("2026-11-22"), "{file} names a run date");
    }
    let scan = read(&format!(
        "{RENDERER}/path_cache/tests_shade_residual/scan.rs"
    ));
    let doc = doc_block(&scan, "const SCAN_BOUNDS");
    assert!(doc.contains("no two comb wavelengths"), "{doc}");
    assert!(!doc.contains("give the same mean"), "{doc}");
}

/// No "as before", "Written for", run date or "today" in the
/// estimator check and hardware test comments.
#[test]
fn estimator_and_hardware_test_comments_describe_the_present() {
    let mod_rs = read(&format!("{RENDERER}/gpu/estimator_check/mod.rs"));
    let chunking = section(
        &mod_rs,
        "let chunk_tuples = if whole_pixels {",
        "let mut result = TransportDispatch",
    );
    assert!(
        chunking.contains("// Any other shape of self-test: one dispatch."),
        "{chunking}"
    );
    assert!(!chunking.contains("as before"), "{chunking}");
    assert!(!mod_rs.contains("one dispatch, as before"));
    // The hardware tests carry no run narration. The scan sees the file only when it
    // still holds the test named below.
    let hardware = read(&format!("{RENDERER}/gpu/frame/gpu_hardware_tests.rs"));
    assert!(
        hardware.contains("fn reduce_drops_non_finite_samples_like_its_cpu_twin("),
        "gpu_hardware_tests.rs was not scanned"
    );
    let chunk_test = doc_text(
        &hardware,
        "fn wavefront_1080p_dispatch_does_not_error_as_the_ema_grows(",
    );
    assert!(
        chunk_test.contains("A full-size (1920x1080) wavefront dispatch must not error."),
        "{chunk_test}"
    );
    let exposure = doc_text(&hardware, "fn the_hdr_exposure_scales_the_gpu_frame(");
    assert!(
        exposure.contains("twice the frame at exposure 1"),
        "{exposure}"
    );
    // The block states what the test bounds (the request against the storage binding
    // limit as the chunk size grows) and carries no run narration.
    assert!(
        chunk_test.contains(
            "must stay within the storage binding limit as the EMA-driven chunk size grows"
        ),
        "{chunk_test}"
    );
    for block in [&chunk_test, &exposure] {
        for phrase in [
            "Written for",
            "run of",
            "2026-",
            "showed no difference",
            "half percent",
        ] {
            assert!(!block.contains(phrase), "`{phrase}` in {block}");
        }
    }
    assert!(!hardware.contains("Written for the half percent"));
    assert!(!hardware.contains("The run of 2026-11-22"));
    let furnace = read(&format!("{RENDERER}/gpu/estimator_check/furnace.rs"));
    let doc = doc_text(&furnace, "pub(super) const FURNACE_DEFAULT_MAX_BOUNCES");
    assert!(
        doc.contains(
            "Separate from `optics::raytracer::DEFAULT_MAX_BOUNCES`: the two are not tied."
        ),
        "{doc}"
    );
    assert!(!doc.contains("equals today"), "{doc}");
    assert!(!furnace.contains("equals today"));
    assert!(!furnace.contains("2026-11-22"));
}

/// The workgroup limit and the pool bound are written with digit separators
/// (`unreadable_literal`), never as a bare five-digit decimal.
#[test]
fn the_workgroup_limit_literals_have_digit_separators() {
    let frame = read(&format!("{RENDERER}/gpu/frame/mod.rs"));
    assert!(frame.contains("const MAX_WORKGROUPS_PER_DIMENSION: usize = 65_535;"));
    for file in ["accumulate.rs", "tests.rs", "sorted_plan.rs", "dispatch.rs"] {
        let source = read(&format!("{RENDERER}/gpu/frame/{file}"));
        assert!(source.len() > 200, "{file} was not scanned");
        for line in source.lines() {
            let code = line.split("//").next().unwrap_or("");
            if code.contains('"') {
                continue;
            }
            assert!(!code.contains("65535"), "{file}: bare literal in `{line}`");
        }
    }
    let wavefront = [
        "gpu/event_wavefront/accumulate/sizing.rs",
        "gpu/event_wavefront/tests.rs",
    ];
    for file in wavefront {
        let source = read(&format!("{RENDERER}/{file}"));
        assert!(
            source.contains("65_535"),
            "{file} was not scanned for the limit"
        );
        for line in source.lines() {
            let code = line.split("//").next().unwrap_or("");
            assert!(!code.contains("65535"), "{file}: bare literal in `{line}`");
        }
    }
}

/// The `//` comment text inside the function of `source` that starts with `signature`, as one
/// line; empty when the function is missing.
fn body_comments(source: &str, signature: &str) -> String {
    let body = source.find(signature).map_or("", |from| &source[from..]);
    let body = body.find("\n}").map_or(body, |end| &body[..end]);
    body.lines()
        .filter_map(|line| line.trim().strip_prefix("//"))
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}

/// What is wrong with the walk-off documentation: the budget's doc block, the comment of the
/// case builder, and the two names they refer to, each looked up where it must be declared.
fn walk_off_diagnostics(kernel: &str, optics: &str) -> Vec<&'static str> {
    let doc = pleochroma_rules::doc_block(kernel, "const WALK_OFF_ULP_BUDGET").unwrap_or_default();
    let cases = body_comments(kernel, "fn build_walk_off_cases()");
    let tangent = optics
        .find("pub fn walk_off_tan(")
        .map_or("", |from| &optics[from..]);
    let tangent = tangent
        .find("\n    }")
        .map_or(tangent, |end| &tangent[..end]);
    [
        (
            doc.starts_with("Walk-off is a few multiplies, a square root and a `normalize`,"),
            "WALK_OFF_ULP_BUDGET: the doc does not open with what the kernel does",
        ),
        (
            doc.contains("`EIGEN_POLARIZATION_ULP_BUDGET`")
                && kernel.contains("\nconst EIGEN_POLARIZATION_ULP_BUDGET: u32"),
            "WALK_OFF_ULP_BUDGET: the budget it names is not declared beside it",
        ),
        (
            cases.contains("the early return of `walk_off_tan` for indices closer than 1e-5"),
            "build_walk_off_cases: the comment does not name the early return of `walk_off_tan`",
        ),
        (
            tangent.contains("(n_o - n_e).abs() < 1e-5"),
            "walk_off_tan: no such function with that early return",
        ),
    ]
    .into_iter()
    .filter_map(|(holds, message)| (!holds).then_some(message))
    .collect()
}

/// The walk-off budget doc says what the kernel does (no
/// trig) and the comment of the case builder names the real early return.
#[test]
fn the_walk_off_check_docs_name_what_the_kernel_does() {
    let kernel = read(&format!(
        "{RENDERER}/gpu/transport_check/eigenmodes_uniaxial.rs"
    ));
    let optics = read("src/optics/birefringence/uniaxial.rs");
    assert_eq!(walk_off_diagnostics(&kernel, &optics), [] as [&str; 0]);
    assert!(
        !kernel.contains("delta.abs()"),
        "an early-out on a `delta` that does not exist"
    );
}

/// Each fault is reported on its own item while every other sentence of the
/// files stays: a preamble before the budget doc, the `walk_off_tan` sentence moved to an
/// unrelated item, and the function it names renamed away. Fails when a check reads the whole
/// file or accepts the doc for holding the sentence somewhere.
#[test]
fn a_stale_preamble_a_moved_name_and_a_missing_target_are_each_reported() {
    let kernel = read(&format!(
        "{RENDERER}/gpu/transport_check/eigenmodes_uniaxial.rs"
    ));
    let optics = read("src/optics/birefringence/uniaxial.rs");
    let edited = |text: &str, from: &str, to: &str| {
        assert!(text.contains(from), "the fixture edit found no `{from}`");
        text.replacen(from, to, 1)
    };

    let stale = edited(
        &kernel,
        "/// Walk-off is a few multiplies",
        "/// Walk-off used to need two trig calls.\n/// Walk-off is a few multiplies",
    );
    assert_eq!(
        walk_off_diagnostics(&stale, &optics),
        ["WALK_OFF_ULP_BUDGET: the doc does not open with what the kernel does"]
    );

    let moved = edited(
        &kernel,
        "`walk_off_tan` for indices",
        "the tangent for indices",
    );
    let moved = edited(
        &moved,
        "fn cpu_walk_off(",
        "// the early return of `walk_off_tan` for indices closer than 1e-5\nfn cpu_walk_off(",
    );
    assert_eq!(
        walk_off_diagnostics(&moved, &optics),
        ["build_walk_off_cases: the comment does not name the early return of `walk_off_tan`"]
    );

    let renamed = edited(&optics, "pub fn walk_off_tan(", "pub fn walk_off_tangent(");
    assert_eq!(
        walk_off_diagnostics(&kernel, &renamed),
        ["walk_off_tan: no such function with that early return"]
    );
}

/// In the Rust frame module and in the WGSL port the comment about
/// `frame_mode_from_e` sits on that function and `AXIAL_SIN_SQ` keeps its own comment.
#[test]
fn the_frame_mode_comment_sits_on_the_function_it_describes() {
    let rust = read("src/optics/raytracer/uniaxial_fresnel/frame.rs");
    assert!(doc_block(&rust, "const fn frame_mode_from_e(").contains("`H = k x E`"));
    assert!(!doc_block(&rust, "const AXIAL_SIN_SQ").contains("H = k x E"));
    let wgsl = read(&format!(
        "{RENDERER}/shaders/transport_physics/06_uniaxial_fullwave_complex.wgsl"
    ));
    let lines: Vec<&str> = wgsl.lines().collect();
    let above = |prefix: &str| {
        let at = lines
            .iter()
            .position(|line| line.starts_with(prefix))
            .unwrap_or_else(|| panic!("no `{prefix}`"));
        lines[at - 1]
    };
    assert!(above("fn frame_mode_from_e(").contains("frame::frame_mode_from_e"));
    assert!(above("const AXIAL_SIN_SQ").contains("frame::AXIAL_SIN_SQ"));
}

/// History wording ("as before") left in docs and comments of the
/// renderer is gone.
#[test]
fn renderer_docs_do_not_say_as_before() {
    for (file, phrase) in [
        ("accel.rs", "renders as before"),
        ("path_cache/eligibility.rs", "path tracer as before"),
        (
            "gpu/event_wavefront/tool_tests.rs",
            "bound exactly as before",
        ),
        (
            "gpu/event_wavefront/tool_tests.rs",
            "slots the kernels had before",
        ),
    ] {
        let source = read(&format!("{RENDERER}/{file}"));
        assert!(source.len() > 200, "{file} was not scanned");
        assert!(!source.contains(phrase), "{file}: `{phrase}`");
    }
    // The present sentence of each place, on the block of the item it belongs to.
    let eligibility = read(&format!("{RENDERER}/path_cache/eligibility.rs"));
    let module = section(
        &eligibility,
        "//! Which stones",
        "//! [`check_eligibility`]",
    );
    assert!(
        module.contains("is traced by the path tracer in full."),
        "{module}"
    );
    let tool_tests = read(&format!("{RENDERER}/gpu/event_wavefront/tool_tests.rs"));
    let binding = doc_text(
        &tool_tests,
        "fn the_planes_binding_is_sized_to_the_planes_and_the_tool_records(",
    );
    assert!(
        binding
            .contains("A planar stone is bound at the packed plane length with no tool records."),
        "{binding}"
    );
    let slots = doc_text(&tool_tests, "fn no_kernel_binds_anything_for_the_tools(");
    assert!(
        slots.contains("so no kernel needs an extra slot"),
        "{slots}"
    );
}

/// Every `.rs` file under `dir`, collected by walking the folder.
fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
    for entry in entries {
        let path = entry.expect("a readable directory entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// The doc of every bench case under `benches/` states what the case measures;
/// no bench doc forecasts the effect of a fix.
#[test]
fn bench_docs_hold_no_forecast_of_a_fix() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("benches");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    files.sort();
    assert!(files.len() >= 8, "only {} bench files read", files.len());
    // The doc sentences that use the word without forecasting; each must be found exactly once.
    let mut exempt = [("most pixels should see the paper", 0usize)];
    let forbidden = [
        "should",
        "Should",
        "a fix",
        "A fix",
        "will lower",
        "would lower",
        "is expected to",
        "the review counts",
    ];
    let mut benches = 0;
    for path in &files {
        let name = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .display()
            .to_string();
        let source = fs::read_to_string(path).unwrap_or_else(|error| panic!("{name}: {error}"));
        for (index, line) in source.lines().enumerate() {
            let line = line.trim();
            if !line.starts_with("///") && !line.starts_with("//!") {
                continue;
            }
            let mut text = line.to_string();
            for (sentence, seen) in &mut exempt {
                if text.contains(*sentence) {
                    *seen += 1;
                    text = text.replace(*sentence, "");
                }
            }
            for word in forbidden {
                assert!(
                    !text.contains(word),
                    "{name}:{}: a forecast (`{word}`) in `{line}`",
                    index + 1
                );
            }
        }
        let lines: Vec<&str> = source.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            if !line.trim_start().starts_with("#[divan::bench") {
                continue;
            }
            let signature = lines[at + 1..]
                .iter()
                .map(|next| next.trim_start())
                .find(|next| next.starts_with("fn "))
                .unwrap_or_else(|| panic!("{name}: no function follows the bench at line {at}"));
            let function = &signature[3..signature.find('(').expect("a parameter list")];
            let doc = doc_block(&source, &format!("fn {function}("));
            assert!(!doc.is_empty(), "{name}: bench `{function}` has no doc");
            benches += 1;
        }
    }
    for (sentence, seen) in exempt {
        assert_eq!(
            seen, 1,
            "the exempt sentence `{sentence}` was not found once"
        );
    }
    assert!(benches >= 60, "only {benches} bench cases seen");
}

/// The guard of the event wavefront (`a_failed_chunk_leaves_the_callers_buffer_untouched`)
/// and the guard of the megakernel (`a_failed_frame_leaves_accum_untouched_and_a_finished_one_adds_its_sums`)
/// both say in their doc what stays untouched, and both exist as tests.
#[test]
fn both_failed_pass_guards_state_what_they_leave_untouched() {
    let sizing = read("src/renderer/gpu/event_wavefront/accumulate/sizing.rs");
    let failure = read("src/renderer/gpu/frame/failure.rs");
    let wavefront = "fn a_failed_chunk_leaves_the_callers_buffer_untouched(";
    let megakernel = "fn a_failed_frame_leaves_accum_untouched_and_a_finished_one_adds_its_sums(";
    let doc = doc_text(&sizing, wavefront);
    assert!(
        doc.contains("leaves the caller's buffer as it was"),
        "{doc}"
    );
    let doc = doc_text(&failure, megakernel);
    assert!(
        doc.contains("leaves the caller's `accum` as it was"),
        "{doc}"
    );
    for (source, signature) in [(&sizing, wavefront), (&failure, megakernel)] {
        let lines: Vec<&str> = source.lines().collect();
        let at = lines
            .iter()
            .position(|line| line.trim_start().starts_with(signature))
            .expect("the guard is present");
        assert_eq!(lines[at - 1].trim(), "#[test]", "{signature} is not a test");
    }
    assert!(sizing.contains("assert_eq!(accum, vec![start; 6]);"));
    assert!(failure.contains("the chunks drained before the error must not stay in accum"));
}

/// The docs of the public furnace items do not link the private or `pub(super)`
/// constants (plain backticks instead), so `rustdoc::private_intra_doc_links` has nothing to
/// report.
#[test]
fn public_furnace_docs_do_not_link_private_constants() {
    let source = read(&format!("{RENDERER}/gpu/estimator_check/furnace.rs"));
    let private = [
        "FURNACE_CONVERGENCE_TOLERANCE",
        "FROSTED_FURNACE_CONVERGENCE_TOLERANCE",
        "SCATTERING_FURNACE_CONVERGENCE_TOLERANCE",
        "EDGE_ROUNDING_FURNACE_CONVERGENCE_TOLERANCE",
        "FURNACE_Z_GATE",
        "FURNACE_DEFAULT_MAX_BOUNCES",
        "SCATTERING_FURNACE_MAX_BOUNCES",
    ];
    let public = [
        "pub fn run_furnace(",
        "pub fn run_furnace_frosted_girdle(",
        "pub fn run_furnace_scattering(",
        "pub fn run_furnace_edge_rounding(",
        "pub fn run_furnace_nee_equality_frosted(",
        "pub fn run_furnace_nee_equality_scattering(",
        "pub fn run_furnace_scattering_same_estimator_at_the_default_cap(",
        "pub fn passed(",
        "pub fn passed_with_tolerance(",
        "pub fn passed_same_estimator(",
        "pub fn passed_frosted_girdle(",
        "pub fn passed_scattering(",
        "pub fn passed_edge_rounding(",
    ];
    for signature in public {
        let doc = doc_block(&source, signature);
        for name in private {
            assert!(
                !doc.contains(&format!("[`{name}`]")),
                "{signature} links the private `{name}`"
            );
        }
    }
}
