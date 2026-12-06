#Requires -Version 7

<#
.SYNOPSIS
  Runs the Windows checks: the pins that the companion direction match changes, one GPU build
  of the changed kernels, the staged megakernel's tests and the sorted wavefront's tests, on this
  machine's default adapter (the AMD Radeon integrated GPU on Vulkan; set WGPU_BACKEND=dx12 first
  to test DX12), the cut app's pins that hold Windows values, the pins the 2026-12-04 review
  owes (metrics golden, white-point probe, dispersion and body-color values, WGSL copies list),
  and the streaming preview pipeline's pins (a stream picture equals the single-picture render
  bit for bit on this adapter; the protocol 47 wire bytes and version).

.DESCRIPTION
  Runs each command from the repo root, keeps going when one fails, and writes:
    C:\temp\mcp2\owner_runs\windows\<timestamp>\<nn>-<name>.log   full output of each command
    C:\temp\mcp2\owner_runs\windows\<timestamp>\summary.md        exit code and duration per command
    C:\temp\mcp2\owner_runs\windows\LATEST.txt                    path of the newest run folder
  Steps 8 and 15 re-pin (they rewrite tests/data/metrics_golden_0_11_1.txt and the explore
  goldens in pleochroma-cut-core's src/explore/tests/fixtures); every other pin's printed value is read from the logs
  afterwards.

.PARAMETER Repo
  The repository root (default C:\Users\ngussek\Dev\Rust\diagram_loader).

.PARAMETER SkipGpu
  Skip the GPU steps (gpu-changed-kernels, staged-megakernel, sorted-wavefront and stream-bits),
  for a run of the CPU pins only (the tracer's, the cut app's and the protocol's).
#>
param(
    [string]$Repo = 'C:\Users\ngussek\Dev\Rust\diagram_loader',
    [switch]$SkipGpu
)

$ErrorActionPreference = 'Continue'
# The engine switches never come from the caller's shell: steps 3 to 5 compare against the
# production engine, the staged megakernel (the staged and sorted twins switch their engine per
# renderer). Run with `.\`, this also clears them in the calling session.
Remove-Item -ErrorAction SilentlyContinue -Path Env:PLEOCHROMA_SORTED, Env:PLEOCHROMA_STAGED,
    Env:PLEOCHROMA_GATED_LOOP, Env:PLEOCHROMA_GPU_PIPELINE, Env:PLEOCHROMA_WRITE_METRICS_GOLDEN
$stamp = Get-Date -Format 'yyyy-MM-dd_HHmmss'
$root = 'C:\temp\mcp2\owner_runs\windows'
$out = Join-Path $root $stamp
New-Item -ItemType Directory -Force -Path $out | Out-Null
Set-Content -Path (Join-Path $root 'LATEST.txt') -Value $out
$summary = Join-Path $out 'summary.md'

Set-Content -Path $summary -Value @(
    "# Windows pin run $stamp",
    '',
    "Repo: $Repo",
    '',
    '| Step | Name | Exit | Verdict | Minutes | Command |',
    '|---|---|---|---|---|---|'
)

# The companion direction match (|a - b|^2 <= 2e-6) changes the traced samples of every dispersive
# stone. The cpu_accumulate pins hold Windows bits (ignored off Windows; Diamond and Zircon, both
# dispersive). The raytracer goldens are shared with Linux, so this run shows whether the Linux
# re-pin holds here. Step 3 builds the changed kernels on this machine's GPU: the production
# megakernel, its exit-collection variant on Diamond and Zircon, and the event wavefront's
# collection. The AMD driver has crashed on naga-valid WGSL with loop-indexed arrays before
# (collect_leaf_weight loops over an array parameter). No step checks the version: no test pins a
# version literal. Step 4 runs the staged megakernel's tests (the default engine, switched off
# with PLEOCHROMA_STAGED=0): its twins against the megakernel on Zircon and Diamond with the stage
# ends [3], [2, 5] and [1, 2, 3]. Its WGSL copies the path state through loop-indexed local arrays
# (spectral_transport_staged.wgsl), the pattern this driver has crashed on. Step 5 runs the sorted
# wavefront's tests (opt-in through PLEOCHROMA_SORTED): its twins against the megakernel, the
# exactly-once accounting, the exit collection and the decline, and the naga checks of its two
# units. Both run on this machine's default adapter (the AMD Radeon integrated GPU on Vulkan, whose
# pipeline cache keeps compiled kernels between runs; under WGPU_BACKEND=dx12 wgpu keeps none and
# every GPU test compiles its class's kernels). Step 3's --include-ignored also runs the
# exit-collection twin, which the workspace run ignores (it takes over 60 s).
#
# Steps 6 and 7 are the cut app's pins that only a Windows run can check, in its default build
# (no GPU is used). Step 6: the six pins that hold Windows bits and are ignored off Windows
# (solid_status_is_pinned, retarget_output_is_pinned and the four pin_*_frame of the solid
# preview). Step 7: the cutting sheet and diagram byte pins, whose first fixture has a
# cfg(windows) pair of its own; the workspace run ignores the test (over 60 s), hence
# --include-ignored. A failed pin prints the values this machine computes.
$steps = @(
    @{ Name = 'cpu-accumulate-pins'; Gpu = $false
       Display = 'cargo test -p pleochroma --features gpu --lib renderer::gpu::pin_tests -- --nocapture'
       Command = { cargo test -p pleochroma --features gpu --lib renderer::gpu::pin_tests -- --nocapture } }
    @{ Name = 'raytracer-tests'; Gpu = $false
       Display = 'cargo test -p pleochroma --features gpu --test raytracer_tests -- --nocapture'
       Command = { cargo test -p pleochroma --features gpu --test raytracer_tests -- --nocapture } }
    @{ Name = 'gpu-changed-kernels'; Gpu = $true
       Display = 'cargo test -p pleochroma --features gpu --lib -- renderer::gpu_backend::tests renderer::gpu::frame::collect_hardware_tests renderer::gpu::event_wavefront::tests::ew_exit_collection_follows_the_megakernel --include-ignored --nocapture --test-threads 1'
       Command = { cargo test -p pleochroma --features gpu --lib -- renderer::gpu_backend::tests renderer::gpu::frame::collect_hardware_tests renderer::gpu::event_wavefront::tests::ew_exit_collection_follows_the_megakernel --include-ignored --nocapture --test-threads 1 } }
    @{ Name = 'staged-megakernel'; Gpu = $true
       Display = 'cargo test -p pleochroma --features gpu --lib -- renderer::gpu::frame::staged::tests --nocapture --test-threads 1'
       Command = { cargo test -p pleochroma --features gpu --lib -- renderer::gpu::frame::staged::tests --nocapture --test-threads 1 } }
    @{ Name = 'sorted-wavefront'; Gpu = $true
       Display = 'cargo test -p pleochroma --features gpu --lib -- renderer::gpu::frame::sorted_tests renderer::shader_validation_sorted_tests --include-ignored --nocapture --test-threads 1'
       Command = { cargo test -p pleochroma --features gpu --lib -- renderer::gpu::frame::sorted_tests renderer::shader_validation_sorted_tests --include-ignored --nocapture --test-threads 1 } }
    @{ Name = 'cut-windows-pins'; Gpu = $false
       Display = 'cargo test -p pleochroma-cut --lib -- gui::editor::identity_pins::solid_status_is_pinned gui::editor::identity_pins::retarget_output_is_pinned gui::solid_preview::preview_state::tests::pins::pin_ --nocapture'
       Command = { cargo test -p pleochroma-cut --lib -- gui::editor::identity_pins::solid_status_is_pinned gui::editor::identity_pins::retarget_output_is_pinned gui::solid_preview::preview_state::tests::pins::pin_ --nocapture } }
    @{ Name = 'cut-sheet-bytes'; Gpu = $false
       Display = 'cargo test -p pleochroma-cut --lib -- gui::editor::identity_pins::cutting_sheet_and_diagram_bytes_are_pinned --include-ignored --nocapture'
       Command = { cargo test -p pleochroma-cut --lib -- gui::editor::identity_pins::cutting_sheet_and_diagram_bytes_are_pinned --include-ignored --nocapture } }
    # Steps 8 to 12: the pins the 2026-12-04 L0/L1 review owes (no GPU needed).
    # Step 8 re-records tests/data/metrics_golden_0_11_1.txt (the only step that writes a pin);
    # step 9 then reads it back. The writer must finish first, so they are separate steps.
    @{ Name = 'metrics-golden-write'; Gpu = $false; Env = @{ PLEOCHROMA_WRITE_METRICS_GOLDEN = '1' }
       Display = 'PLEOCHROMA_WRITE_METRICS_GOLDEN=1 cargo test -p pleochroma --features gpu --lib -- --ignored color::metrics::aset_golden_tests::write_metrics_golden --nocapture'
       Command = { cargo test -p pleochroma --features gpu --lib -- --ignored color::metrics::aset_golden_tests::write_metrics_golden --nocapture } }
    @{ Name = 'metrics-golden-read'; Gpu = $false
       Display = 'cargo test -p pleochroma --features gpu --lib -- color::metrics::aset_golden_tests --nocapture'
       Command = { cargo test -p pleochroma --features gpu --lib -- color::metrics::aset_golden_tests --nocapture } }
    # Step 10 (H5-2): the light-tent luminance ratio, pinned at 1.5031 (+-15 %).
    @{ Name = 'white-point-probe'; Gpu = $false
       Display = 'cargo test -p pleochroma --features gpu --test white_point light_tent_table_luminance_floor -- --nocapture'
       Command = { cargo test -p pleochroma --features gpu --test white_point light_tent_table_luminance_floor -- --nocapture } }
    # Step 11 (B8-1/2/3, C3-3): the moved Cauchy A, Malitson and D-line values and the body-color
    # band widths. A failed pin prints the computed value.
    @{ Name = 'dispersion-and-body-color'; Gpu = $false
       Display = 'cargo test -p pleochroma --features gpu --lib -- optics::materials::tests optics::absorption optics::chromophore --nocapture'
       Command = { cargo test -p pleochroma --features gpu --lib -- optics::materials::tests optics::absorption optics::chromophore --nocapture } }
    # Step 12 (F2-G5): prints the exact list of WGSL function names defined more than once, which
    # replaces the `>= 15` canary.
    @{ Name = 'wgsl-copies-list'; Gpu = $false
       Display = 'cargo test -p pleochroma --features gpu --lib -- renderer::shader_validation_tests::copies --nocapture'
       Command = { cargo test -p pleochroma --features gpu --lib -- renderer::shader_validation_tests::copies --nocapture } }
    # Steps 13 and 14: the streaming preview pipeline (2026-12-04). Step 13 runs the stream on
    # this machine's adapter, whose default ring is two deep (integrated): every stream picture
    # must equal its single-picture render bit for bit at rings 2, 3 and 4
    # (stream_matches_single_picture_bits, stream_growing_picture_mid_stream), plus declines,
    # cancel and the hand-over to a single-picture caller; the stream's CPU tests (fake stepper)
    # and the frame renderer's hardware tests (per-slot scratch) run with them. A skipped GPU
    # test fails here (PLEOCHROMA_REQUIRE_GPU). Step 14: the protocol 47 pins (the Welcome bytes
    # with its trailing batch_credits, the version constant and the handshake's "v47" text,
    # the credit admission rules).
    @{ Name = 'stream-bits'; Gpu = $true
       Display = 'cargo test -p pleochroma --features gpu --lib -- renderer::gpu_backend::stream:: renderer::gpu::frame::gpu_hardware_tests --include-ignored --nocapture --test-threads 1'
       Command = { cargo test -p pleochroma --features gpu --lib -- renderer::gpu_backend::stream:: renderer::gpu::frame::gpu_hardware_tests --include-ignored --nocapture --test-threads 1 } }
    @{ Name = 'protocol-47-pins'; Gpu = $false
       Display = 'cargo test -p pleochroma-net --features render --lib -- messages:: handshake:: --nocapture'
       Command = { cargo test -p pleochroma-net --features render --lib -- messages:: handshake:: --nocapture } }
    # Step 15 re-records the explore goldens (src/explore/tests/fixtures of pleochroma-cut-core);
    # step 16 reads them back. Separate steps, as for the metrics golden.
    @{ Name = 'explore-goldens-write'; Gpu = $false; Env = @{ PLEOCHROMA_WRITE_EXPLORE_GOLDENS = '1' }
       Display = 'PLEOCHROMA_WRITE_EXPLORE_GOLDENS=1 cargo test -p pleochroma-cut-core --lib -- --ignored write_explore_goldens --nocapture'
       Command = { cargo test -p pleochroma-cut-core --lib -- --ignored write_explore_goldens --nocapture } }
    @{ Name = 'explore-goldens-read'; Gpu = $false
       Display = 'cargo test -p pleochroma-cut-core --lib -- explore::tests::golden --nocapture'
       Command = { cargo test -p pleochroma-cut-core --lib -- explore::tests::golden --nocapture } }
)
if ($SkipGpu) { $steps = @($steps | Where-Object { -not $_.Gpu }) }
$total = $steps.Count

$index = 0
foreach ($step in $steps) {
    $index += 1
    $tag = '[{0:D2}/{1:D2}]' -f $index, $total
    $log = Join-Path $out ('{0:D2}-{1}.log' -f $index, $step.Name)
    Write-Host "$tag $($step.Display)"
    if ($step.Gpu) { $env:PLEOCHROMA_REQUIRE_GPU = '1' }
    $stepEnv = if ($step.Env) { $step.Env } else { @{} }
    foreach ($key in $stepEnv.Keys) { Set-Item -Path "Env:$key" -Value $stepEnv[$key] }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Push-Location $Repo
    try {
        & $step.Command *> $log
        $code = $LASTEXITCODE
    } catch {
        $_ | Out-String | Add-Content -Path $log
        $code = -1
    } finally {
        Pop-Location
        Remove-Item Env:PLEOCHROMA_REQUIRE_GPU -ErrorAction SilentlyContinue
        foreach ($key in $stepEnv.Keys) { Remove-Item -Path "Env:$key" -ErrorAction SilentlyContinue }
    }
    $sw.Stop()
    $minutes = [math]::Round($sw.Elapsed.TotalMinutes, 1)
    $verdict = if ($code -eq 0) { 'ok' } else { 'FAILED' }
    Write-Host "$tag $verdict ($minutes min)"
    Add-Content -Path $summary -Value ("| {0} | {1} | {2} | {3} | {4} | ``{5}`` |" -f $tag, $step.Name, $code, $verdict, $minutes, $step.Display)
}

Write-Host "Done. Summary: $summary"
