# Figure golden target evidence

Use one checkout and its reviewed [reference](../pleochroma/tests/data/figure_golden.json) for all
three readers. Record the checkout revision, `rustc -Vv`, toolchain, build flags, requested
Cargo profile and exact execution command or browser entry point with the JSON output. The
reader reports the target and actual optimization level compiled into the binary.

Each positive result must name these six cases exactly once and report success.

- `plate`
- `roof`
- `pentalume_sapphire`
- `peridot_trefoil`
- `emerald_estuary`
- `round_brilliant_zircon`

Run each case's negative control separately from the measurements. The control checks the
unmodified fixture and then adds one point to its recorded Brilliance. The evidence must name
the fixture and `brilliance_pct`, show no structural problem, and report exactly one failed field.
Keep all six control records, even if a measurement fails.

## Windows

Build and run on the Windows host, using its x86-64 MSVC toolchain. The positive selector prints
one `figure-golden-evidence` JSON record without writing the fixture. The second command selects
six `figure-golden-control` tests. Keep the executable output and the executed counts.

```text
cargo test -p pleochroma --target x86_64-pc-windows-msvc --profile quick-release --test figure_golden -- --ignored --exact figure_golden_evidence --nocapture
cargo test -p pleochroma --target x86_64-pc-windows-msvc --profile quick-release --test figure_golden -- figure_golden_control_ --nocapture
```

## Browser

Build the standalone WebAssembly example. Use the resulting example artifact, with the
`wasm-bindgen` CLI version matching the checkout's locked `wasm-bindgen` library.

```text
cargo build -p pleochroma-web-core --example figure_golden_web --target wasm32-unknown-unknown --profile quick-release
wasm-bindgen <path-to-figure_golden_web.wasm> --target web --out-dir <local-output-directory>
```

Copy [figure_golden.html](../pleochroma-web-core/examples/figure_golden.html) into that output
directory. Serve it over loopback HTTP and open it in the browser. The page imports only its
local WebAssembly module and its generated JavaScript. **Compare all six fixtures** executes
the positive cases. Select each control fixture and press **Run this control** to get its own
record. Save every result with **Download JSON evidence**. The download includes the browser
user agent and the entry point along with the full Rust report.

## Android

Use the authorized target device or runner. Select its ABI and build the mobile-core test for
that ABI with the workspace's NDK toolchain. For an ARM64 device the build is:

```text
cargo ndk -t arm64-v8a test -p pleochroma-mobile-core --test figure_golden --profile quick-release --no-run
```

Use the `figure_golden` executable produced by this build, not a host executable. Push it with
ADB to a writable executable directory on the authorized device, then run it there with
`--ignored --exact figure_golden_evidence --nocapture`. Run the same executable again with
`figure_golden_control_ --nocapture`. Record the ABI, device or runner, exit status, executed
test counts and stdout. The report's `run_target` must describe the Android build. The test
includes its record in the binary and opens no design database.

## Masks and class counts

The table-up mask is checked against the reviewed record. It is also saved as one `0` or `1`
per cell in row order. The reviewed reference supplies each tilt's two cell counts and three
figures but does not contain its exact hit mask. Each target saves its measured tilt masks
with the expected mask marked absent. Preserve the native measurement separately. Compare the
target's mask to the native measurement by fixture id, axis index and tilt index, with
matching angles and grid. A match against that measurement does not add a reference pin.

The class counts are the actual ledger's counts. Expected class counts come from the reviewed
percentages, which must round-trip to one integer count. At a tilt, the lit count is the
remainder after window and extinct, and the expected extinct-by-head count is absent. The
weighted zone comparisons include their per-cell contributions, so the recorded deviation
can be checked even when two cells' changes cancel in the total.
