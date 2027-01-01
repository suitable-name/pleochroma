#!/usr/bin/env bash
# Every pin test of the workspace: the values that a test records bit for bit (or byte for byte)
# and compares on the next run. Pins that hold bits of the platform math library are recorded for
# x86_64 Linux with glibc only and are ignored on other platforms, so this script is where they are
# checked. Run it on the Linux GPU machine whenever a change may move a pin. A failed pin prints
# the values this machine computes, in the form the source holds them.
#
# Every step uses the one test build of scripts/run_tests_on_request.sh (the whole workspace, the
# shared feature set, quick-release), so no step compiles a selection of its own. A step's filters
# therefore run in every test binary of its target kind; the crate it names is the one whose pins
# it is for.
#
# Usage (from the repository root, or with --repo):
#   bash scripts/run_pins.sh [--repo DIR] [--list] [--no-gpu] [--write-explore-goldens]
#                            [--timeout DURATION] [--stall SECONDS] [--stock-driver]
#
#   --repo DIR          repository root (default: the current directory)
#   --list              only print the steps (name, cpu, gpu or write, crate, target, filters);
#                       nothing runs
#   --no-gpu            leave out the steps that need the graphics card
#   --write-explore-goldens
#                       first write the explore goldens again
#                       (crates/pleochroma-cut-core/src/explore/tests/fixtures), then read them
#                       back. The only step that writes files of the tree, never without this
#                       option
#   --timeout DURATION  hard stop per step (default 2h; `timeout` syntax)
#   --stall SECONDS     a step is killed after this long without a new log line (default 3600)
#   --stock-driver      the GPU tests use Mesa's stock shader compiler instead of the RADV
#                       scheduler workaround the app applies (scripts/radv_workaround.sh)
#
# Each step runs even when an earlier one failed. A GPU step runs with PLEOCHROMA_REQUIRE_GPU=1
# (a test that would skip without a graphics card fails) and one test thread. The engine switches
# (PLEOCHROMA_SORTED, PLEOCHROMA_STAGED, PLEOCHROMA_GATED_LOOP, PLEOCHROMA_GPU_PIPELINE) never
# come from the caller's shell.
#
# Output: <repo>/owner-run-logs/pins-<timestamp>/ with one log per step, summary.md (exit code,
# passed and failed tests, minutes per step) and failed.txt. The script exits 1 when a step
# failed, warned, stalled or ran no test.
#
# The filters are checked against the sources by crates/pleochroma/tests/run_scripts_facts.rs,
# which also fails for a Linux pin that no step here runs.

set -u

REPO="$(pwd)"
LIST_ONLY=0
NO_GPU=0
WRITE_GOLDENS=0
TIMEOUT=2h
STALL=3600
RADV=on
while [ $# -gt 0 ]; do
    case "$1" in
        --repo) REPO="$2"; shift 2 ;;
        --list) LIST_ONLY=1; shift ;;
        --no-gpu) NO_GPU=1; shift ;;
        --write-explore-goldens) WRITE_GOLDENS=1; shift ;;
        --timeout) TIMEOUT="$2"; shift 2 ;;
        --stall) STALL="$2"; shift 2 ;;
        --stock-driver) RADV=off; shift ;;
        -h|--help) sed -n '2,/^$/p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

# Neither the engine switches nor the golden writers come from the caller's shell.
unset PLEOCHROMA_GATED_LOOP PLEOCHROMA_STAGED PLEOCHROMA_SORTED PLEOCHROMA_GPU_PIPELINE
unset PLEOCHROMA_WRITE_EXPLORE_GOLDENS PLEOCHROMA_WRITE_FIGURE_GOLDEN

if [ "$LIST_ONLY" -eq 0 ]; then
    . "$REPO/scripts/lib_checks.sh"
    checks_setup pins
    check_runner -
fi

# pin_step NAME cpu|gpu|write CRATE lib|test:TARGET FILTER... [--include-ignored]: one step,
# listed, skipped or run. It runs the shared test build (BUILD_ARGS of lib_checks.sh) with that
# target flag and passes the filters and flags to the test binaries. `write` is the step that
# records golden files: it runs the ignored writer with its environment switch.
pin_step() {
    local name="$1" device="$2" package="$3" target="$4"; shift 4
    if [ "$LIST_ONLY" -eq 1 ]; then
        printf '%-26s %-5s %-22s %-28s %s\n' "$name" "$device" "$package" "$target" "$*"
        return
    fi
    local label="$package.$name"
    local -a kind=(--lib) settings=("$RUNNER_ENV") flags=(--nocapture)
    case "$target" in
        lib) ;;
        test:*) kind=(--test "${target#test:}") ;;
        *) echo "unknown target: $target" >&2; exit 2 ;;
    esac
    case "$device" in
        cpu) ;;
        gpu)
            if [ "$NO_GPU" -eq 1 ]; then
                skip_step "$label" "--no-gpu"
                return
            fi
            settings+=(PLEOCHROMA_REQUIRE_GPU=1)
            flags+=(--test-threads 1)
            ;;
        write)
            settings+=(PLEOCHROMA_WRITE_EXPLORE_GOLDENS=1)
            flags+=(--ignored)
            ;;
        *) echo "unknown device: $device" >&2; exit 2 ;;
    esac
    local linux_evidence=0 selection="default,$MAIN_FEATURES"
    case "$name" in
        cpu-accumulate-pins|sheet-bytes|solid-identity-pins)
            linux_evidence=1
            settings+=("PLEOCHROMA_CHECK_FEATURES=$selection")
            # Keep libtest result rows intact while retaining successful pin diagnostics.
            flags=(--show-output)
            ;;
    esac
    local -a command=(env "${settings[@]}" cargo test "${BUILD_ARGS[@]}" "${kind[@]}"
        --no-fail-fast -- "$@")
    if [ "$linux_evidence" -eq 1 ]; then
        step "$label.list" "${command[@]}" --list
    fi
    test_step "$label" "${command[@]}" "${flags[@]}"
    if [ "$linux_evidence" -eq 1 ]; then
        step "$label.evidence" python3 "$REPO/scripts/check_tool.py" pin-signoff \
            "$REPO/scripts/linux_pin_cases.txt" "$name" "$selection" \
            "$OUT_DIR/$label.list.log" "$OUT_DIR/$label.log"
    fi
}

# --- pleochroma: the CPU tracer, its records, the shader texts ---

pin_step cpu-accumulate-pins cpu pleochroma lib \
    renderer::gpu::pin_tests
pin_step raytracer-goldens cpu pleochroma test:raytracer_tests \
    golden_regression pleochroic_biaxial_wiring illuminant_color_shift
pin_step tracer-checksum cpu pleochroma test:simd_bench_rays \
    the_pinned_tracer_checksum_is_what_the_tracer_computes
pin_step figure-golden-read cpu pleochroma test:figure_golden \
    figures_match_the_golden_file
pin_step white-point-probe cpu pleochroma test:white_point \
    light_tent_table_luminance_floor
pin_step denoiser-pins cpu pleochroma test:denoise_tests
pin_step geometry-bits cpu pleochroma lib \
    geometry::brep::tests::from_planes_is_bitwise_deterministic \
    geometry::stone_metrics::tests::measure::measure_solid_figures_are_pinned_bit_for_bit
pin_step environment-and-output-bits cpu pleochroma lib \
    optics::raytracer::environment::tests_pins \
    optics::raytracer::environment::tests::baseline_tests \
    optics::raytracer::transport::reference_tests::pack_sig_pin \
    renderer::tonemap::tests renderer::frame_denoise::tests
pin_step cache-and-probe-constants cpu pleochroma lib \
    renderer::path_cache::tests_followups \
    renderer::path_cache::tests_signature::branch_step_pins \
    renderer::path_cache::tests_positions::the_probe_environment_constants_are_pinned \
    renderer::whitted::tests_prep::the_fire_probe_constants_are_pinned
pin_step dispersion-and-body-color cpu pleochroma lib \
    optics::materials::tests optics::materials::variants optics::absorption optics::chromophore
pin_step shader-and-kernel-pins cpu pleochroma lib \
    renderer::shader_validation_tests::copies renderer::shader_validation_tests::text_pins \
    renderer::shader_validation_tests::perf_pins renderer::gpu::frame::browser_path_pin_tests \
    renderer::gpu::frame::doc_pin_tests shader_fixtures::tests

# --- the other crates ---

if [ "$WRITE_GOLDENS" -eq 1 ]; then
    # The writer must finish before the reader starts, so they are two steps.
    pin_step explore-goldens-write write pleochroma-cut-core lib \
        write_explore_goldens
fi
pin_step explore-goldens-read cpu pleochroma-cut-core lib \
    explore::tests::golden
pin_step meet-masts-golden cpu pleochroma-cut-core test:meet_masts_golden \
    solved_masts_match_the_golden_bit_for_bit
pin_step pebble-offset-pins cpu pleochroma-cut-core lib \
    rough_plan::shape::tests_pebble::pinned_pebble_offsets_are_the_fixed_point
pin_step protocol-bytes cpu pleochroma-net lib \
    messages:: handshake::
pin_step web-wire-bytes cpu pleochroma-web-core lib \
    protocol::tests solve::deep_tests
pin_step solid-preview-frames cpu pleochroma-solid lib \
    preview::tests::desktop_and_web \
    preview::tests::concave_frames::concave_fixture_frames_are_pinned preview::test_pins::
pin_step solid-diagram-and-mesh-pins cpu pleochroma-solid lib \
    diagram2d::vector::tests_pins mesh_cache::tests::identity_tests
pin_step shared-editor-pins cpu pleochroma-editor lib \
    session::tests::the_scripted_sequence_matches_the_desktop_pin ri_range::tests
pin_step vault-text-pins cpu pleochroma-vault lib \
    local::inclusion_effects
pin_step mobile-figure-golden cpu pleochroma-mobile-core test:figure_golden \
    figures_match_the_golden_on_this_target

# --- the desktop app (no graphics card) ---

pin_step editor-pins cpu pleochroma-cut lib \
    gui::editor::identity_pins::
# Over 60 s in the workspace run, which ignores it, hence --include-ignored.
pin_step sheet-bytes cpu pleochroma-cut lib \
    gui::editor::identity_pins::edit_sheet_retarget_optimize::cutting_sheet_and_diagram_bytes_are_pinned \
    --include-ignored
pin_step render-bytes cpu pleochroma-cut lib \
    bridge::export_thread::render_setup_pins bridge::render_thread::denoise::tests
pin_step solid-preview-frames cpu pleochroma-cut lib \
    gui::solid_preview::preview_state::tests::pins
pin_step concave-pick-pin cpu pleochroma-cut test:concave_tier_round_trip \
    the_solid_pick_buffer_is_the_same_before_and_after_the_native_file_and_shows_the_tools
pin_step solid-identity-pins cpu pleochroma-cut test:solid_identity_pins

# --- the graphics card: one test at a time, on this machine's default adapter ---

pin_step gpu-changed-kernels gpu pleochroma lib \
    renderer::gpu_backend::tests renderer::gpu_backend::zoned_tests \
    renderer::gpu::frame::collect_hardware_tests \
    renderer::gpu::event_wavefront::tests::ew_exit_collection_follows_the_megakernel \
    --include-ignored
pin_step staged-megakernel gpu pleochroma lib \
    renderer::gpu::frame::staged::tests
pin_step sorted-wavefront gpu pleochroma lib \
    renderer::gpu::frame::sorted_tests renderer::shader_validation_sorted_tests --include-ignored
pin_step stream-bits gpu pleochroma lib \
    renderer::gpu_backend::stream:: renderer::gpu::frame::gpu_hardware_tests --include-ignored

[ "$LIST_ONLY" -eq 1 ] || checks_finish
