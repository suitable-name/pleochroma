# pleochroma-cut

[![#MadeWithSlint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg#gh-light-mode-only)](https://slint.dev)
[![#MadeWithSlint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg#gh-dark-mode-only)](https://slint.dev)

The desktop faceting-design editor: browse, search, and render your own
faceting-design library with `pleochroma`'s full spectral renderer, and edit
cutting instructions with material retargeting and a solid inspection view.
Import and export your own `.asc` files.

Built with [Slint](https://slint.dev/). This crate is both a library
(`pleochroma_cut`) and a binary (`pleochroma-cut`) — the library exposes
`gui::build_main_window()`, a fully-wired, not-yet-shown `MainWindow`.

## Documentation map

This file is the entry point: building, what the app does, and the code
structure. Deeper material lives alongside it in `docs/`:

- [`docs/settings.md`](docs/settings.md) — the settings file's location,
  persistence guarantees, render-quality controls, and the remote endpoint
  (coordinator) configuration.
- [`docs/remote-rendering.md`](docs/remote-rendering.md) — the
  preview-then-handoff model: how the live view shares its sample budget with the
  remote coordinator, full-data vs. final-picture transfer, HDR scenes, and how
  denoising and the TLS connection are handled across that.
- [`docs/export.md`](docs/export.md) — how design-file import (`.asc`, `.gem`,
  `.gcs`) and `.asc` export work, and the high-resolution still export.
- [`docs/file-association.md`](docs/file-association.md) — opening `.psdd` files
  from the system (for whoever packages the program).
- [`docs/gpu.md`](docs/gpu.md) — the `gpu` feature and exactly when and why a
  frame falls back from GPU to the CPU tracer.
- [`docs/manual/README.md`](docs/manual/README.md) — the user manual, for
  lapidaries using the app rather than developers working on it.

## Build and run

```
cargo build -p pleochroma-cut
cargo run -p pleochroma-cut
```

`build.rs` compiles `ui/app.slint` at build time, which pulls in `theme.slint`,
`types.slint`, and everything under `ui/components/`. The crate needs no platform
setup beyond what Slint itself requires.

**Where the library lives.** The local catalog database is the file named by
`PLEOCHROMA_LIBRARY` if set; else `facet_diagrams.sqlite` in the process's current
working directory when that file exists; else `facet_diagrams.sqlite` beside
`settings.toml` in the per-user app folder (created there on the first start, so a
Start-menu or Microsoft Store launch never tries to write into the install folder).
Exports are unaffected by this — every export asks where to save via a native
dialog, and `./exports/` is only the suggested default.

### Icon and console behaviour

`build.rs` embeds `assets/icon.ico` as a Windows resource, which covers both Explorer's
view of the `.exe` and the window's own titlebar/taskbar icon — a Win32 window with no
icon of its own falls back to the executable's first icon resource, so nothing needs to
ship alongside the binary. Regenerate the icon with:

```
python scripts/make-icons.py
```

(from the repository root). A **release** build sets `windows_subsystem = "windows"`,
so launching the `.exe` directly does not open an empty console beside the window. A **debug** build keeps its
console, so `cargo run` still shows panics during development. A release build has no
console to write to, so `main.rs` installs a `tracing` subscriber
(`install_tracing_subscriber`) that writes to stderr, filtered by `RUST_LOG` (default
`warn`, `info` for `pleochroma` and `pleochroma_cut`), and also to `pleochroma-cut.log`
(beside the executable, else the temp directory) when the program is started with
`--log`. Anything added to it must not write to stdout.

### The `gpu` feature

```
cargo build -p pleochroma-cut --features gpu
```

Routes both the viewport's progressive accumulation *and* the high-resolution
export worker through `pleochroma`'s verified GPU megakernel instead of the
multithreaded CPU tracer. **Off by default.** The fallback to the CPU tracer is
per frame (per batch, for an export), not per session, and is a normal outcome,
not an error — see [`docs/gpu.md`](docs/gpu.md) for exactly when and why it
happens.

### The `beam` feature (retired)

```
cargo build -p pleochroma-cut --features beam
```

**Beam tracing is retired.** The code stays and keeps compiling with this feature, which
is **off by default** and chains to `pleochroma/beam`. Every beam setting is off by default.
In the standard build the Beam Tracing boxes (export dialog, tilt video section) and the two
beam Preferences switches are not shown. Saved settings keep their beam choices: the standard
build reads them and writes them back unchanged, but never uses them. A render job that asks
for beams loads and renders without them, with the note "Beam tracing off: this build has no
beam tracer."; if the path cache is also asked for, it is used. Kept beams share the
`render_cache` folder and its disk limit, so the standard build's limit and Clear Path Cache can
delete them.

### The `adaptive-sampling` feature

```
cargo build -p pleochroma-cut --features adaptive-sampling
```

Adaptive sampling is an **optional build feature, off by default** (the `beam` feature
includes it). In the standard build the Adaptive Sampling box (export dialog, tilt video
section) and the Preferences switch "Adaptive Sampling in the Viewport" are not shown. Saved
settings keep their adaptive choices: the standard build reads them and writes them back
unchanged, but never uses them. A render job that asks for adaptive sampling loads and renders
at its own samples per pixel, with the note "Adaptive sampling off: this build has no adaptive
sampling." The command line and the worker have the same feature; without it `--adaptive`,
`--target-noise`, `--min-spp`, `--noise-metric` and `--gpu-convergence` are unknown flags, and a
worker or coordinator refuses a live pass as an unsupported request (code 5).

### Linux notes

**Mesa's AMD driver (RADV).** Its shader compiler mis-schedules the GPU megakernel, so stones
with color zones (a play-of-color structure) or oriented inclusions can render too bright or
with errors on the GPU (the CPU is right). When the program finds RADV on Linux it asks once
(**RADV Shader Workaround**): **Restart With Workaround**, **Not Now** or **Don't Use It**. The
answer is stored as `radv_scheduler_workaround = "on"|"off"` in `settings.toml` (absent: not
asked yet) and read in `main` before any thread or GPU call, which sets `ACO_DEBUG=nosched`
(one constant, `pleochroma::renderer::gpu_driver::RADV_ACO_DEBUG`) and gives Mesa a shader
cache folder of its own, `<cache>/pleochroma-cut/mesa-shader-cache-nosched`. GPU rendering is
about 10 % slower and the first GPU render after switching it on recompiles the shaders once.
Change it later in Preferences > Graphics Driver (**Restart Now** restarts at once). A restart
passes the same arguments plus `--restarted-from=<pid>`; the new instance waits for the old
one to exit before it opens the library. An `ACO_DEBUG` you set yourself is never overridden
(and a restart keeps it); when it already contains `nosched` the shader cache folder still moves.
It only concerns Mesa's AMD driver. The headless worker has the same switch:
`--radv-workaround on|off` or `PLEOCHROMA_RADV_WORKAROUND`.

### Preview batch pipeline

Generate Previews traces its pictures on this computer's graphics card through one GPU stream
(`GpuBackend::open_stream`): producer threads prepare the pictures, the stream keeps several
chunks queued across picture boundaries, and an encoder pool saves each result as it arrives.
Solid and Ray-Traced batches, and every batch of a build without the `gpu` feature, render one
picture per local lane instead. The pipeline a batch runs is logged once at its start on the
target `pleochroma_cut::render_bench`. One environment variable, read once at start, tunes the
stream:

- `PLEOCHROMA_STREAM_RING=2|3|4`: the stream's chunk ring depth. Unset, it is 3 on a discrete
  graphics card and 2 on an integrated one. See `crates/pleochroma/docs/gpu.md`, "Streaming
  batches".

`PLEOCHROMA_GPU_TIMING=1` still splits each chunk's time (see `docs/live-render-benchmark.md`), and
while a stream runs a debug line on `pleochroma_cut::render_bench` every 5 s shows its busy share.

## What it does

- Search and filter your library by title/designer, shape, gear, and range
  filters on refractive index, L/W ratio, volume, and facet count.
- View a diagram in 3D with `pleochroma`'s full spectral path tracer — orbit camera,
  adjustable lighting/exposure/material/quality, live optical-metrics readouts
  (brilliance/fire/scintillation/windowing/extinction) and a tilt-performance
  analysis graph — 181 measured tilt angles (1° steps from −90° to +90°) swept at
  four camera azimuths (0°, 45°, 90°, 135°), switchable or overlaid, with a hover
  readout that interpolates between the measured points.
- View the cutting-instructions table (facet/angle/index/notes) and any attached
  original files.
- Edit tab: drag the angle, depth, or index handle on a selected facet in the
  Solid viewport (Solid, Path-traced, or Both view) to tilt, move, or turn its
  whole tier live, with snapping (Shift for fine steps, a Snap pill to turn it
  off), the tiers that follow outlined before you let go, and one undo step per
  drag — see Chapter 13 of the manual.
- Import your own `.asc`, `.gem` (GemCAD) or `.gcs` (Gem Cut Studio) file(s) — a
  single file, or a folder, optionally including its subfolders — into the local
  library (`.gem` and `.gcs` are converted to `.asc` cutting instructions). Imports run off the UI
  thread with progress, and geometry-derived metadata (proportions, and a
  conservatively classified shape) is measured at import rather than left blank.
  Export a diagram back out as `.asc` — either its
  original attached file, byte-for-byte, or reconstructed from the stored
  angle/index table if no original is attached (a reconstructed file is
  explicitly marked as such — see `pleochroma-formats`'s and `pleochroma-vault`'s READMEs
  on `mark_reconstructed`).
- Rename/delete library entries.
- Export a high-resolution still — 1080p, 4K, or a custom size up to 8192×8192,
  at up to 32768 samples per pixel, in sRGB / Display P3 / Rec.2020 (the two
  wide-gamut choices carry an embedded ICC profile) — with a live thumbnail of
  the render as it progresses.
- Every path the app asks for — import source, environment map, certificate
  folder, and each export destination — is chosen through a native OS file
  dialog; the text fields remain, so a pasted path still works.
- Offload rendering to a remote `pleochroma-worker serve` coordinator (which can
  spread it over the render workers that join it) over mutual TLS, with a
  preview-then-handoff model while the camera is moving — see
  [`docs/remote-rendering.md`](docs/remote-rendering.md).

## Structure

```
src/
  lib.rs            slint::include_modules!(), pub mod gui, crate-private bridge/settings
  main.rs           entry point + the release-build windows_subsystem attribute
  gui/              callback wiring, one module per area of the UI
    mod.rs            module list; main_window.rs builds and wires the MainWindow
    library/          browse/search/filter, detail loading, import / rename / delete /
                      export-.asc, remote library switch and mirror
    editor/           the Edit sub-tab: tier list, solve, Deep Solve/Optimize/Retarget,
                      the worked-example guide, templates, `.psdd` design files
    render/           camera/lighting, materials/quality, the high-resolution export's
                      UI side (render_export/)
    remote/           the Remote Coordinator form, Test connection, enrollment, and
                      the preview-then-handoff orchestrator (orchestrator/)
    batch/            catalogue-wide preview and tilt-curve batches
    tilt/             tilt profile, hover preview, tilt video export
    solid_preview/    the solid inspection view
    optics/           crystal optics, custom materials, tilt-curve paths
  bridge/           everything off the UI thread, plus pure logic it depends on
    render_thread/    the local progressive render loop, RenderContext, denoise/display
    export_thread/    the high-resolution export worker (local + remote engines)
    remote/           enrollment, the mutual-TLS connection driver (remote_render/),
                      the pure handoff state machine (handoff.rs), the live remote
                      lane, the HDR/remote guard, HDR maps as protocol assets
    sample_cursor/    the shared sample cursor (from pleochroma-dispatch) + live epoch
    frame_cache/      per-geometry caches: remote-frame denoise guides (prepass:
                      pleochroma::renderer::guide_pass), girdle finish, stone width
    library/          library protocol client, local/remote source, pull mirror
    pixel_buffer.rs   zero-copy RGBA8 -> SharedPixelBuffer transfer
    preview_render.rs cached catalogue-preview rendering
  settings/
    model/            pure data/logic (no Slint or threading dependency)
    store.rs          on-disk TOML load/save, infallible on failure
    persist.rs        debounced background writer
assets/
  icon.ico, icon.png  generated by scripts/make-icons.py
ui/
  app.slint, theme.slint, types.slint, components/*.slint, icons/*.svg
```

`MainWindow` (`ui/app.slint`) layout: a top toolbar (search, shape/gear filters,
range sliders, import, the Remote Coordinator panel with its denoise toggle), a
diagram-list panel on the left, and on the right a detail header plus three
tabs — the 3D viewport, the cutting-instructions table, and attachments.

## Testing

```
cargo test -p pleochroma-cut
```

Most coverage is inline `#[cfg(test)]`; `tests/` holds the integration suites (the UI
harness behind the `ui-harness` feature, UI screenshots, theme-token and guide checks).
What the inline tests cover:
the `HandoffMachine` state machine exhaustively (including an all-state-pairs
no-panic sweep), settings TOML round trips (including the remote endpoint, the
migration from the old worker list, and `PreviewScale::Custom`), the debounced
settings writer, the HDR/remote guard, the live remote lane, tonemap/denoise
correctness and the "denoise is a no-op at converged sample counts" property,
quality-preset label/index round trips, and filename sanitization. The Slint
windows are driven by the UI harness in `tests/ui_harness` (feature `ui-harness`).
Beam tests do not run under `cargo test`, not even with `--all-features`: they compile
only with `--cfg beam_tests` (plus the `beam` feature). Run them on request from the
repository root with `bash scripts/run_beam_tests.sh`.
**Nothing in the automated tests exercises a live socket to a `pleochroma-worker`**;
that is checked by hand.
