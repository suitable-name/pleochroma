# Scripts

Every script states its usage and output in its own header. Run them from the repository root
unless the header says otherwise. Shell scripts are kept LF (`.gitattributes`). They call cargo
with full commands, never the aliases of `.cargo/config.toml`, because `.cargo` is not in git:
a clone has neither the aliases nor that file's x86-64-v3 and mold flags.

## Test and measurement rounds (Linux GPU box)

| Script | What it does |
| --- | --- |
| `run_all_checks.sh` | The complete check round: every clippy configuration (default, all features, the web GPU features, the worker alone, wasm32 with the browser app's wasm32 test targets, Android through cargo-ndk), ONE test build with every feature but ui-harness and render-bench (all tests and doctests), the browser app's native page tests, the few tests that exist only while a feature is off (each in a small build that runs only them; `off-gpu` builds pleochroma with no feature and runs the stub backend's tests), and the `ui` part (`ui-lib` runs the desktop harness library tests with `ui-harness`, then `ui-harness` runs the desktop UI scenarios). Pure harness tests run in both library configurations. `--parts clippy,test,feature-off,ui` picks parts; `--parts clippy,signoff` runs the sign-off cases of `signoff_cases.txt` and fails when one did not run. |
| `run_tests_on_request.sh` | The long tests, after `run_all_checks.sh` and with its test build: every ignored test that is a check (over 60 s, statistical, GPU-heavy), found by listing the test binaries, so new ones need no list. Ignored tools (manual probes, diagnostics, writers, network, corpus, CUDA, release-only) are left out; `selected.txt` and `left-out.txt` in the log folder show both. `--list` only lists, `--only TEXT` narrows. |
| `run_pins.sh` | Every pin test of the workspace, one step per crate and purpose: the values recorded bit for bit, with those that hold the platform math library's bits (recorded for x86_64 Linux with glibc only). `--list` prints the steps, `--no-gpu` leaves out the graphics card steps, `--write-explore-goldens` writes the explore goldens again before reading them. It runs on the same test build as `run_tests_on_request.sh`. |
| `lib_checks.sh`, `check_tool.py` | Shared by the three scripts above (not run by hand): the step runner with its stall detector and summary, the test build's feature set (`cargo metadata`), the feature-off tests and the ignored tools. `skipped.txt` in the log folder names the tests that reported a skip, for example a missing design; where Python and PowerShell are installed, `PLEOCHROMA_REQUIRE_PYTHON` and `PLEOCHROMA_REQUIRE_PWSH` are set, so their tests fail instead of skipping. |
| `run_full_round.sh` | The GPU test and measurement round: retest, bench, cache-note, speed and ui. `--with-m1` adds the m1 rows (plain rows with exit collection against kept-cache rows, which render branching through `--path-cache`). It verifies only what changed since the last run and writes one summary. Options: `--gate-repro N`, `--hang-repro N` and `--exit-repro N` (the stall reproduction arms of the retest), `--bench-typical` (the bench runs s2_sapphire and s3_small on the default engines, for a machine whose frames split between the CPU and the GPU), `--speed-parts LIST` (the parts of `eng_speed_experiments.sh`, for example `S`), `--with-adaptive` (the adaptive sampling tests and bench rows, see below), and the on-request tests. |
| `retest.sh` | Part retest: the tests that the current fixes need (clippy, the CPU tests, the GPU twin tests, the CPU tracer's integration goldens in step 02e, the GPU equivalence harness and the crates' module tests), with the stall reproduction arms (`--gate-repro N`, `--hang-repro N`, `--exit-repro N`) and a stall dump. It lints the `adaptive-sampling` feature builds every run; `--with-adaptive` adds the tests of those features. |
| `bench_render_accel.sh` | Part bench: builds the CLI and runs `benchmarks/render_accel/run.sh` on the still scenes, then writes one verdict table per optimization. |
| `eng_speed_experiments.sh` | Part speed: engine measurements on s1_glints; by default parts S (the megakernel against the staged kernel) and E (the sorted wavefront against both, each image compared with the megakernel's); part H (hybrid rule) on request. Every row renders with exit collection. |
| `fresh_sources.sh` | Sourced by every entry script that runs cargo on the Linux box, not run by hand. Before the first cargo command it compares the hash of the source files' content with the one stored at the last run (`target/.pleochroma-sources-stamp`). When they differ it gives every source file the current time, so cargo rebuilds what changed even when the files keep older timestamps (cargo does not then rerun a build script). It also provides `sources_hash`, the `sources:` figure of the `Repo:` line. It does nothing off Linux or on a `/mnt/` checkout. |

## Optional adaptive sampling

Adaptive sampling is an optional build feature (`adaptive-sampling`, off by default) of `pleochroma-cut`,
`pleochroma-cli` and `pleochroma-worker`. The regular rounds build without it and check what a standard build
does: a job file that asks for it renders without it and prints a note, and a worker refuses live passes. Retest
step 01f lints the feature builds every round. `run_full_round.sh --with-adaptive` (or `retest.sh --with-adaptive`)
adds their tests (04a, 05c, 06e) and `bench_render_accel.sh --with-adaptive` the adaptive rows, built with the
feature into `target/adaptive`.

## Builds and packaging

| Script | What it does |
| --- | --- |
| `pgo-bolt-build.sh` | PGO, optionally with BOLT, for pleochroma-worker and pleochroma-cut (Linux). |
| `pgo-bolt-trainer.sh` | Profiles the trainer CLI for PGO/BOLT. |
| `pgo-build.ps1` | PGO release builds of pleochroma-cut and pleochroma-worker on Windows. |
| `make-store-package.ps1` | Downloads the scalar GPU builds of Cut and the Worker from the latest GitHub release and packs them into one MSIX (two Start Menu entries). |
| `make-icons.py`, `make-store-icons.py` | Generate the Windows icons and the store and Play assets. |
| `package-macos.sh`, `prepare-macos-workflow.py`, `verify-macos-archive.py` | The macOS workflow (`.github/workflows/build-macos.yml`): preflight, packaging, archive check. |

## Shader and video tools

| Script | What it does |
| --- | --- |
| `wgsl-bisect.sh`, `wgsl-bisect.ps1` | Rebuild the shaders with one `PLEOCHROMA_WGSL_BISECT` revert at a time and run the GPU equivalence harness for each. `wgsl-bisect.sh` applies the RADV scheduler workaround of `radv_workaround.sh`; `--stock-driver` leaves it off. |
| `merge.ps1` | Muxes an SRT subtitle file into an MP4. |

## Coverage and test quality (on request)

| Script | What it does |
| --- | --- |
| `run_coverage.sh` | The merged coverage round (cargo-llvm-cov, instrumented, with the release-speed `coverage` profile and `target/llvm-cov-target/coverage`): every test configuration of the regular rounds (default features, the shared feature set, the feature-off tests, the long ignored tests, the UI harness) with `--no-report`, then one merged report: summary table, html, lcov, json, the ranked gap list, the WGSL entry point check and the per-crate ratchet. `--parts clean,base,features,feature-off,ignored,ui,report` picks parts; `doc` and `gpu-harness` are opt-in; `--branch` needs nightly; `--diff-base REF` lists changed lines no test covers (diff-cover). The first run writes `owner-run-logs/coverage-baseline.json`, later runs fail when a crate loses coverage; `--update-baseline` accepts a new level. |
| `coverage_tool.py` | Used by `run_coverage.sh`: `gaps` ranks uncovered code by crate weight and git churn, `wgsl` lists the compute entry points no GPU test names, `ratchet` compares per-crate line coverage with the baseline. Run by hand on a detailed branch export: `branch-inventory` and `branch-compare` (below; the comparison lives in `coverage_compare.py` and the checks of logs, profiles, rows and owners in `coverage_evidence.py`, which it imports). |
| `run_mutants.sh` | cargo-mutants on the pure crates (`--crates`), or on `--file` globs and `--in-diff REF` for the large ones: shows the code that runs under a test without any test checking its result (missed mutants per crate in `missed-<crate>.txt`). |
| `worker_evidence_runs.sh` | The run records of the worker's evidence ledger (`apps/pleochroma-worker/tests/worker_evidence/runs/`), one listing and one run for each configuration its reviewed records name; `--coverage` also writes the `coverage` rows of `reached.tsv`; `--toolchain NAME` picks the toolchain. |
| `run_fuzz.sh` | cargo-fuzz on the targets of a `fuzz/` crate (`--seconds` per target, nightly). Without a `fuzz/` crate it lists the targets to write first (the format parsers and the wire decoders). |

### Branch inventory of a solver folder

The targeted run of the meet solver (nightly, `cargo-llvm-cov`, default features, the `coverage`
profile, the lib tests whose name contains `meet_solver`). `--show-output` keeps the skip lines in the
log. The report step's output is a log too: it carries the `mismatched data` warning. `--profiles`
names cargo-llvm-cov's folder, `llvm-cov-target` below the target directory in use.

```sh
cargo +nightly llvm-cov clean --workspace
cargo +nightly llvm-cov --branch --profile coverage --no-report -p pleochroma --lib \
    -- meet_solver --show-output > solver-tests.log 2>&1
cargo +nightly llvm-cov report --branch --profile coverage --json \
    --disable-default-ignore-filename-regex \
    --ignore-filename-regex '(^|/)(vendor|target)/|/\.cargo/|/rustc/' \
    --output-path solver-branches.json > solver-report.log 2>&1
{ rustc +nightly --version --verbose; cargo +nightly llvm-cov --version; } > solver-toolchain.txt
python3 scripts/coverage_tool.py branch-inventory --export solver-branches.json \
    --source crates/pleochroma/src/geometry/meet_solver --log solver-tests.log solver-report.log \
    --profiles target/llvm-cov-target --toolchain solver-toolchain.txt \
    --revision "$(git rev-parse HEAD)" \
    --invocation "cargo +nightly llvm-cov --branch --profile coverage -p pleochroma --lib -- meet_solver" \
    --out solver-inventory.json --report solver-inventory.md
```

The whole round instead: `bash scripts/run_coverage.sh --toolchain nightly --branch`, then
`branch-inventory` with its `branches.json` and every `cov-*.log` of the run as `--log`.

Compare two inventories of the same folder with
`python3 scripts/coverage_tool.py branch-compare --before old.json --after new.json`. It exits 1 on a
lost outcome, a missing file, function or test target, lost detail, a new uncovered production outcome
or production code turned into test code; `--justify FILE` names documented moves and removals with
their reasons. It also rejects a run with a profile warning, another invocation, toolchain or
llvm-cov version, a closure that stopped running and records that carry fewer outcomes than llvm-cov
counts.

The optimizer. `coverage_owners_optimize.txt` assigns every gap to its step.

```sh
cargo +nightly llvm-cov clean --workspace
cargo +nightly llvm-cov --branch --profile coverage --no-report -p pleochroma-cut-core --lib \
    -- optimize:: --show-output > optimize-tests.log 2>&1
cargo +nightly llvm-cov report --branch --profile coverage --json \
    --disable-default-ignore-filename-regex \
    --ignore-filename-regex '(^|/)(vendor|target)/|/\.cargo/|/rustc/' \
    --output-path optimize-branches.json > optimize-report.log 2>&1
{ rustc +nightly --version --verbose; cargo +nightly llvm-cov --version; } > optimize-toolchain.txt
python3 scripts/coverage_tool.py branch-inventory --export optimize-branches.json \
    --source crates/pleochroma-cut-core/src/optimize --log optimize-tests.log optimize-report.log \
    --profiles target/llvm-cov-target --toolchain optimize-toolchain.txt \
    --owners scripts/coverage_owners_optimize.txt \
    --revision "$(git rev-parse HEAD)" \
    --invocation "cargo +nightly llvm-cov --branch --profile coverage -p pleochroma-cut-core --lib -- optimize::" \
    --out optimize-inventory.json --report optimize-inventory.md
```

To hold the run against the supplied one, add `--expect-passed 323 --expect-ignored 11` (only when the
selection is that run's) and `--rows optimize-rows.txt`: one line per row of the earlier table,
`FILE OUTCOMES MISSED FUNCTIONS UNCALLED [REASON]` with `-` for a figure it does not give, `FILE`
relative to the source folder, and a `TOTAL 935 198 - 28` line. A changed figure needs its reason.
