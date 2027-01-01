# pleochroma-cut — Remote Rendering: Preview-Then-Handoff

How the viewer decides between local CPU rendering and handing a render off to its
configured remote, and how denoising and the TLS connection are handled across that
handoff. For everything else see [the README](../README.md); for the
`RemoteEndpoint` configuration itself see [settings.md](settings.md).

## Update the Whole Fleet Together

The current protocol is **53**. The handshake refuses a peer that speaks another one. Update the
app, every coordinator and every worker together, and restart the workers.

What the protocol carries:

- Batch credits for preview pictures: a worker or coordinator grants each connection a number of
  pictures it may have outstanding, and returns each one as soon as it is done. A coordinator
  spreads the pictures over its joined computers and its own render lane.
- The color zones of a zoned material, sent before each render, tilt-curves, RI-range and
  pattern-score request.
- A family tag byte at the start of a single reply, so that a leftover stream event is never read
  as a failed analysis.
- The name of the figure model in a tilt-curves or pattern-score request, which a computer with
  another model refuses before it traces anything.
- The roles for remote administration.
- The progress of the shader warm-up.
- The RI-range request, which lets the Compute RI Ranges batch run on a worker.
- The pattern-score request, which lets a worker rate the finalists of Design Paths (the figures
  by region and the tilt profile of a stone already solved). The search of Design Paths stays on
  the app's computer.
- In the scene: the Stone Pose, the camera pan, the turn of the HDR map, the estimator, Tray
  Reflection and Stone Shadow.

Each worker computes its own shadow map; map bytes never cross the wire. A live view request gets
a Preview map, and everything else (exports, jobs, final images, batches and the passes of an
adaptive export) gets a Final map.

The estimator travels in the scene. The viewer's choice, exit collection in the app, is
written into every scene, and a worker traces with it, never with its own process default. A
frame that is split between the viewer and workers therefore runs one estimator. A scene without the field reads as the classic estimator (branching). Where exit collection does not apply (an HDR map, Daylight + Sun, a stone with
tools, a rough or ground surface, Tray Reflection) a frame falls back to the classic estimator
on every engine alike.

The camera pan travels in the scene too (`SceneState::camera_pan`, `[x, y]` in image
half-heights, x right and y up in the picture's axes after the roll): where the stone sits in
the picture. Every scene the viewer sends carries the live view's pan (the live view, exports,
tilt videos and jobs); library preview images and tilt curves send `[0.0, 0.0]`. A worker refuses
a pan with a component that is not a number or lies beyond +/-4 (`MAX_CAMERA_PAN`). A scene without the field reads as centered. A pan is camera motion: it
cancels the live remote epoch like an orbit or a roll, so samples of two framings are never
summed.

The Stone Pose travels in the scene as well (`SceneState::stone_pose`, `[tilt, turn, spin]`
in degrees; the key is left out of the JSON when it is `[0, 0, 0]`, and a scene without the key
reads as an unposed stone). Every scene the viewer sends carries the pose shown in
the live view, on either tab (the live view, exports and jobs); tilt requests, library preview images and
metrics send the stone as designed. A worker refuses a component that is not a number ("stone
pose must be finite"), limits tilt to 0 to 180 degrees and wraps turn and spin into 0 to 360,
then turns the stone's facets, tools, crystal axis, color zones and inclusions once per
request, so a frame split between the viewer and workers shows one pose. A worker builds
the Stone Shadow's map itself, for the posed stone.

Adaptive sampling is an optional build feature (`adaptive-sampling`). The
wire definition of its live pass (`LivePassRequest`, `StreamEvent::LivePass`) is in every build.
A worker or coordinator built without the feature answers every `LivePassRequest` with
`StreamEvent::Error` (code `UNSUPPORTED_REQUEST`, 5) and keeps the connection; a standard
coordinator does not forward live passes. A viewer with the feature maps that error to a refusal:
under Local + Remote the tiles are traced on this computer, and under Remote Only the export
fails with "The coordinator failed". A standard build of the app never sends a live pass.


## One Remote Endpoint

The scene carries `SceneState::engine` (`EngineSpec`), and the backdrop is a lit tray.
The live view, exports,
tilt videos, persistent previews and frozen jobs send their selected renderer. In a
Ray-Traced request, sample indices are fixed AA tap indices and a range must fit the
selected tap count. The worker uses the shared CPU chain or the small GPU kernel,
with CPU fallback, and display-only images bypass denoising. A missing engine in
scene JSON defaults to Path-Traced; a peer on another protocol is refused by the handshake.

The viewer talks to exactly **one** remote, `AppSettings::remote`: a coordinator
(`pleochroma-worker serve`, which spreads work over the workers that `join` it and
renders itself only with `--render` — with `--render` and no joined workers it renders
everything itself).
Every feature -- live view, still export, tilt video, batch preview, batch tilt,
library browse and mirror -- uses that endpoint; there is no worker list and no
viewer-side load balancing. A settings file with a `remote_workers` list and no `remote`
is read this way: its first entry becomes the endpoint, the others are dropped, and a notice
at the start of the app names them. "Served by" names a
coordinator as `coordinator (N workers)`; a mid-connection `CAPABILITY_CHANGED` (a
worker joined or left) updates both that label and the persistent connection's cached
capability. A coordinator that loses every lane ends a stream with the
`ALL_WORKERS_LOST` error ("All remote workers were lost"), handled exactly like any
other remote failure below.

## Transfer: Full Data or Final Picture

- **Full Data** (default): float radiance, merged with local samples -- everything
  below.
- **Final Picture Only**, still export and tilt video (export dialog / video section
  "Transfer", default from the endpoint): one `FinalImageRequest` per image or frame.
  The remote renders the whole sample budget, tone-maps it with the SAME
  `pleochroma::renderer::tonemap::tonemap_accumulation` the viewer uses, and returns a
  lossless PNG; the viewer decodes it to RGBA8 and writes it through its own PNG writer,
  so ICC embedding is identical to a local export of that RGBA. Local lanes do not
  normally take part; progress comes from the remote's `PROGRESS` heartbeats; cancel
  sends `CANCEL`. **Exception:** when `AppSettings::contribute_to_final_picture` is
  on (the default) and the export's `ComputeTarget` is `Both`, `worker::final_picture::contribution_allowed`
  lets `final_picture` fork instead: `FinalImageRequest.viewer_samples` reserves a tail
  of the sample budget for the viewer, whose local lanes trace that tail on a scoped
  thread while the remote traces the rest, uploading the sum as `-> CONTRIBUTION`
  for the coordinator to fold in before tone-mapping. If the contribution doesn't
  arrive within the coordinator's wait (or is invalid), the coordinator silently
  renders that tail itself and reports how many samples it had to take back in
  `Stats.reclaimed_samples` — a slow or interrupted local machine never stalls or
  corrupts the export. Every current coordinator implements Final Picture Only (with
  or without joined workers). `UNSUPPORTED_REQUEST` (a remote that does not) falls back
  to full data with one note and is remembered for that remote until it is re-saved;
  any other failure falls back to full data for that image under Local + Remote (a video
  asks again with its next frame, until a second failure); under Remote Only the picture is
  asked for again, up to 5 times in a row with pauses of 15, 30 and 60 seconds, before the
  image fails.
- **Final Picture**, live view (the remote's "Live Transfer", shown in the Render tab and set in the Remote Coordinator dialog): the settled
  epoch sends one `RenderRequest` with `TransferMode::DisplayOnly` over the whole
  budget; the remote streams finished, denoised 8-bit `DISPLAY_FRAME`s, which the viewer
  decodes and shows as they are (no local denoise or tonemap). The coordinator makes
  them with the viewer's own pipeline — `pleochroma::renderer::frame_denoise` over the
  merged sum's average, guide buffers from its own `pleochroma::renderer::guide_pass`
  prepass — so they match what the viewer would have shown for the same samples. 8-bit frames cannot be
  merged with local samples, so the epoch is remote-only: local tracing pauses after
  the handoff exactly like Remote Only (`RenderContext::live_display_only` makes a
  `Both` epoch act as `RemoteOnly`). Drag, cancel and epoch rules are unchanged.
  `UNSUPPORTED_REQUEST` releases the epoch, shows one note, and the view re-dispatches
  with full data; the refusal is remembered until the connection is replaced.

## Full-Data Handoff

While the camera or light is moving, rendering is ordinary local CPU progressive
accumulation — nothing remote-specific happens. A repeating 100ms timer polls
the current camera/light pose; once it has been unchanged for a 250ms debounce
window (counted from the last change, or from the mouse-button release at the
end of a drag, since a held button blocks the settle outright) *and* a remote is
configured, the app hands off (`poll::POSE_SETTLE_DEBOUNCE`):

1. **The drag-time local preview is discarded, never summed into the settled
   image.** A new image *epoch* starts: one shared sample cursor over
   `[0, Target Samples)` plus the remote side's merged sums. Nothing of one epoch
   is ever carried into the next.
2. **Local + Remote (the default): both keep contributing.** The remote lane
   claims chunks from the epoch's cursor, each sized to about 1.5 s of the
   worker's measured rate, and sends one `RenderRequest{first_sample, samples}`
   per chunk on the persistent connection, requesting the next one when the
   previous chunk's `DONE` arrives. The local tracer claims its per-frame range
   from the same cursor, so no absolute sample index is ever traced twice. The
   displayed image is `(local sum + remote sum + in-flight chunk) / (their
   counts)`, denoised once. The epoch is complete once the combined count
   reaches **Target Samples** -- the single global target; there is no separate
   remote sample budget. **Remote Only** pauses local tracing once the
   coordinator has answered and lets the remote lane trace the whole epoch. With no local tracer sharing the epoch,
   each completed chunk doubles the next one's duration, up to 30 s when the
   remote streams its progress (Progressive) or 8 s under Full Data When
   Finished, whose picture changes only when a chunk ends. The worker idles
   from the end of one chunk until the next request reaches it, so fewer, longer
   chunks keep it busier; a drag still cancels the chunk in flight at once.
3. **Failure keeps what arrived.** A chunk that fails (worker error, dropped
   connection, liveness timeout) keeps its valid prefix; the untraced remainder
   goes back to the local tracer (or, in Remote Only, is retried remotely).
   After two failures in a row the lane stops for that epoch with one status
   note -- Local + Remote finishes the image locally; Remote Only falls back to
   local rendering as before. The coordinator is asked again at a settle after a
   pause of 5 seconds, which doubles up to 60 seconds with each further failure
   and ends when it delivers.
4. If the user resumes dragging the camera mid-epoch, the symmetric thing
   happens: a `CANCEL` is sent for the in-flight chunk, the epoch (remote sums
   included) is released, and local previewing resumes from a clean buffer. A
   hidden live view only pauses the lane between chunks; it resumes when the
   live view is visible again.
   Any other release -- a scene or settings change while settled, a
   Live Compute change -- re-dispatches a fresh epoch on its own once the
   scene has been stable for 600ms (`poll::SETTLE_DEBOUNCE`, the edit-burst
   debounce, distinct from the 250ms pose settle above), without waiting for a drag
   (never for a scene that was refused or given up). Each epoch is
   stamped with the scene generation it was dispatched for; the render loop
   releases an epoch whose scene no longer matches the one it traces, so a
   change racing the dispatch can never mix two scenes into one image.
5. **HDR maps render remotely only on an HDR-capable remote.** A
   loaded map travels by content hash (`SceneEnvironment::Hdr`); a remote whose
   `RenderCapability::hdr` is set asks for the bytes once (`NEED_ASSET`, answered
   from `bridge::remote::hdr_asset`) and decodes them with the viewer's own
   builder, so its samples are lit identically. A map with no source file is
   never sent (a file over the protocol's 256 MiB asset limit is refused when
   it is loaded), and a remote
   without HDR support never gets an HDR scene: the live view then renders
   locally (one status note), exactly like exports do -- see
   `bridge::remote::guard`, the one rule every remote path asks.

**Denoising is applied once, to the final merged accumulation buffer — never
per-frame and never per-source.** The À-Trous denoiser runs over the
accumulation's running *average*, never over the raw running sum (feeding
filtered output back into a progressive estimator would bias it), and it's a
single toggle covering the whole image: denoising is a nonlinear operation, so
running it separately on a local partial and a remote partial and then
combining the results would not equal running it once on the true combined
total. The same merge-then-denoise code path is reused for both local-only and
remote-sourced frames (remote `FRAME`/`PREVIEW` payloads carry only XYZ
radiance, never the depth/normal/facet-id guide buffers the denoiser also
needs, so those are regenerated locally with a cheap primary-ray-only prepass —
`pleochroma::renderer::guide_pass`, cached by `bridge::frame_cache::guide_pass` —
before denoising a remote frame). The denoise + tone-map step itself is
`pleochroma::renderer::frame_denoise`, shared with the coordinator's "Final
Picture" display frames.

**One non-finite rule on every backend.** A traced sample with any NaN or ±Inf
component is dropped but still counted (`pleochroma::optics::raytracer::add_finite_sample`,
mirrored in the GPU reduction), on the CPU, the GPU, the export and every remote
alike. Per-pixel sums from different backends therefore merge by plain addition
with the total sample count as the divisor, whichever backend hit a bad sample.

**Payload compression.** Radiance payloads between viewer and remote are
compressed losslessly when both sides support it (byte shuffle + zstd by default,
negotiated in the handshake; raw on loopback or when it would not shrink), so a
compressed delta sums bit-identically to the raw one.

**The mutual-TLS connection is owned by one thread for its whole lifetime.**
TLS record state isn't safely readable and writable from two threads
concurrently the way a plaintext socket split would be, so
in `bridge::remote::remote_render` one thread sleeps until data arrives or a
command comes, whichever is first — mirroring `pleochroma-worker`'s own emitter
design — so a `CANCEL` is written at once. A small second thread only looks
whether data has arrived and never reads it.
The thread reads what has arrived, keeps an unfinished picture, and looks at its
commands between two pieces, so a cancel is written also while a large picture is
on its way.

### Timeouts and Liveness

Every blocking step has a deadline, so a worker that stops responding — a
crash mid-render, a NAT entry expiring, a laptop sleeping — is reported as a
failure rather than leaving the live view frozen on a partial image forever.
The name lookup, the connect, the handshake and every write are each bounded; on
top of that, a
**liveness deadline** watches for a request going too long without a single
event (`FRAME`/`PREVIEW`/`PROGRESS`/`DONE`/`ERROR`) at all.
A picture must arrive within 30 seconds plus its size at 256 KiB per second.

That liveness deadline is two-tiered, not one flat value:

- A generous **first-event timeout** (30s) applies to the wait for a
  dispatch's very first event. A worker's own calibration/warm-up — especially
  at a high resolution combined with a coarse, sample-count cadence — can
  legitimately take longer than the steady-state deadline below. Without this,
  a scenario like 4K with a worker cadence of 20 samples/tick could incorrectly
  report the connection as silent while the worker is genuinely still computing.
- A tighter, worker-heartbeat-derived **steady-state timeout** (8s — four
  times the worker's own guaranteed heartbeat interval of at least one
  `PROGRESS` every 2 seconds, regardless of cadence) applies to every wait
  after that first event.

A separate potential concern would be a thread that owns the connection's
liveness clock doing unrelated CPU-heavy work (a local render tail, denoising,
tone-mapping, PNG encoding) between reads. The connection-owning thread avoids
this: it never does anything but read, apply, and forward; every genuinely
expensive step runs on a different thread (or, on the UI thread, is deferred
via `Weak::upgrade_in_event_loop` rather than run inline). The liveness deadline
is therefore only ever checked immediately after a real, just-attempted, empty
read — see `bridge::remote::remote_render`'s module doc and the "Timeouts and
liveness" and "Why a busy consumer can never make either deadline fire early"
sections in the timeout constants' docs of `bridge::remote::remote_render::connection`
for the full reasoning, constants, and the `liveness_deadline` decision
that picks between the two tiers.

When the deadline does fire, the failure is never silent: the chunk is
handled like any other failed chunk (point 3 above) -- its prefix kept, its
remainder handed back -- and if it was the second failure in a row a note or
toast reports it (including how long the connection had been silent).
