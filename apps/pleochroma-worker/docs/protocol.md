# pleochroma-worker — protocol reference (protocol 53)

How a coordinator executes a viewer's requests over its joined workers, and what each protocol version changed for operators. The [README](../README.md) is the operator's reference (every flag and its default); [`scene.md`](scene.md) describes what a scene carries; [`architecture.md`](architecture.md) describes the inside.

## How a viewer's request is executed

`worker` builds:

- An **export-type** request (a still export, a tilt-video frame, a batch item, a
  "final picture" request) is split into sample chunks over every idle joined worker
  whose pixel limit accepts the image, plus the own lane with `--render`. Chunk sums
  are merged in a fixed order, so the result does not depend on which lane finished
  first. Each viewer certificate has one such job active at a time; further ones wait
  their turn. A small one is not split at all, see **Small pictures** below.
- A **live-view** request runs on the own lane and every idle joined worker that
  accepts the image, so the live view uses all the hardware by default. Without
  `--render` it runs on the joined workers alone.
  `--interactive-workers <n>` caps that at the `n` fastest idle workers (`0` keeps the
  live view on the own lane alone, the lowest-latency path over a slow link; without
  `--render` it then takes the single fastest idle worker), and
  `--pin-interactive-worker <label>` prefers one specific worker (both advanced; see
  the flag table in the [README](../README.md)).
- A lost worker's unfinished chunk goes back to the pool and is retried on another
  lane; a job whose lanes are all gone ends with `ALL_WORKERS_LOST`. With no lane at
  all (no `--render`, no joined worker), a render request is refused with
  `NO_RENDER_CAPACITY`.
- **Live display frames.** For a viewer that asks for finished pictures of the live
  view ("Live Transfer: Final picture" in the GUI), the coordinator averages the merged
  sum, denoises it with the same À-Trous denoiser and guide buffers the GUI uses
  (`pleochroma::renderer::frame_denoise`, guides from
  `pleochroma::renderer::guide_pass`'s primary-ray prepass) and sends tone-mapped
  8-bit frames. A "final picture" export is tone-mapped with the GUI export's own
  function and sent as one lossless PNG.
- **Compression.** Radiance payloads and display pictures are compressed losslessly,
  adaptively: each connection measures how fast its writes drain and picks the codec
  (byte shuffle + zstd on slow links, LZ4 in between, raw on fast ones) for what it
  measured, changing it on the fly if the link changes. A loopback peer always gets raw.
  Nothing needs configuring; `--payload-encoding auto|raw|lz4|zstd[:LEVEL]` on `serve`
  and `join` pins one encoding instead. See `docs/architecture.md`, "Adaptive payload
  compression".

**Small pictures** (`worker` builds). Splitting a picture that takes a fast GPU a
fraction of a second only makes the job wait for the slowest lane, so a small `Batch`
request is rendered whole on **one** lane: on the machine expected to finish it first.
That is an idle joined worker that accepts the image, the own lane (whose pictures share
its GPU), or a busy joined worker the picture then waits for; waiting pictures keep their
order. Until the coordinator has measured the speeds this weighs, the fastest idle joined
worker takes the picture, else the own lane. "Small" is an estimate: the render time on
the fastest eligible worker from the speeds the coordinator has measured
(`--whole-image-secs`, default 2 s), or, before any is known, `width × height × samples`
of at most `--whole-image-pixel-samples` (default 64000000). The request's log line says
`whole_image=true`, how many `lanes` it ran on and on which machines (`on="own"`,
`on="own + gpu-box x2"`: certificate labels, `#id` without one).

Whole-picture jobs do not queue behind each other in the viewer's one-job-at-a-time
turn: one viewer certificate runs up to `--jobs-per-viewer` of them at once (default 8),
each on its own worker connection, so a desktop batch that keeps several pictures in
flight keeps several workers busy. They still count against `--max-job-memory-mib`.
`--whole-image-secs 0 --whole-image-pixel-samples 0` turns the routing off.
Previews arrive as batches (see **Batched previews**); the whole-image routing serves
single requests and exports.

**Batched previews.** A plain worker also serves `BatchRenderRequest`: up to 32 pictures
per request on one persistent connection, each picture answered with a finished sRGB PNG
(byte-identical to the desktop's own preview). The pipeline is a streaming one: the worker
hands out **credits** in `WELCOME.batch_credits` (the pictures the connection may have
outstanding at once), the desktop keeps that many in flight across any number of requests,
and each picture is prepared (pose, tray, camera, surfaces), traced and answered on its
own, so the GPU never waits for a whole request to finish. All connections share one GPU
stream (the stream hub): each connection has a bounded queue of its credits and the hub
serves the queues round-robin, so one desktop cannot starve another. The credits are
`2R + 4` per connection (`R` is the ring depth the stream really uses: 3 on a discrete
GPU, 2 on an integrated one, or `PLEOCHROMA_STREAM_RING`; 3 where no GPU stream exists),
but never more than four times that split among the active connections, and never fewer
than 4. Concave and GPU-declined pictures, and every picture after a device loss, are
traced on a CPU thread of the connection; PNG encoding runs on its own thread. The session
stays open until the desktop closes the socket or the connection has been idle for 10 s.
Each finished request is logged at `info`, with the hub's statistics line while the hub is
running. HDR scenes stay refused in batches. A worker's measured R and Coarse timing
persist across requests.

**A coordinator forwards batches.** It keeps one queue for all viewer connections, served
round-robin, and feeds every machine through the same batch protocol: one batch lane per
joined computer (each over one held connection) plus the coordinator's own lane when it
runs with `--render`. Each picture is placed on the lane expected to finish it first, and
the finished PNGs are passed back to the viewer unchanged. A lane request carries at most
32 pictures, all from one viewer batch, so a viewer's cancel reaches the lanes. Credits are
granted per viewer connection, fixed at `WELCOME`: `max(4, W / n)`, where `W` is the sum of
the batch lane windows the coordinator has or can open (at least 10) and `n` is the number
of active batch sessions plus one. A batch lane's connection goes back to the pool 2 s
after its last answer; a single request that arrives on it keeps working. Give a joined
computer 3 or more `--slots` when exports run during previews. Batches do not count against
`--jobs-per-viewer`. A picture fails only when no machine at all can take batches for
30 s, after its lane was lost 3 times, or after its lane request was refused 2 times.
Each viewer batch is logged at `info` when it ends, as `coordinator: served a batch`, with
`on=` naming the machines that rendered it.

## What the wire carries

A peer on another protocol version is refused at the handshake, so the desktop, Android, the coordinator and every worker are updated together.

**Batches.** `WELCOME` carries `batch_credits` (`0` from a server that takes no batches), and a batch is admitted while its items fit the credits left. The `HELLO` of a joined worker carries its batch credits in a trailing field, and a coordinator serves preview batches: it spreads the pictures over its joined computers and its own lane and passes the PNGs back unchanged.

**Devices, status and logs.** A pairing code reply carries the stored name and the remaining lifetime in seconds (not a point in time of the coordinator's clock), and wipes the code and the link when dropped; `TokenClaimed` carries the id of the code that was used; disconnecting a render computer names its certificate fingerprint (renaming it and removing its access are the device commands, by fingerprint); and the error codes `REQUEST_IN_FLIGHT` and `JOB_STORE_FAILED` exist; log lines carry a run id and a sequence number, and a subscription names the last line it has (`after`) so a reconnect never repeats a line; the status carries the coordinator's clock, which client certificates it accepts, the saved settings and the ones that differ from the running ones, the kind of each render route, the job limits in force, the reason a library did not open, and render rates as `f64`; a tilt-curves, RI-range or pattern-score request of a zoned material is preceded by its color zones, like a render; a Ray-Traced request of a zoned material is preceded by its color zones too, and the Ray-Traced engine renders them; the heartbeat carries `rows_done`, the rows the CPU tracer finished inside a long sub-batch or batch item, and the coordinator fails a worker as stalled only when neither it nor the sample count grows (nor `FRAME` bytes arrive) for 60 seconds.

**Single replies.** The single replies (tilt curves, RI range, pattern score and job) start with a family tag byte (`0xA1` to `0xA4`), so a stream event, which starts with its variant index below `0x80`, can no longer be read as such a reply. A viewer that meets a stream event where it waits for a reply skips a capability change or a pong and drops the connection for any other.

**Figure model.** A tilt-curves request and a pattern-score request name the figure model their figures are for, the pattern-score request beside the pattern model. A computer that runs another model answers `UNSUPPORTED_REQUEST` before it validates the scene or traces anything, and a coordinator answers it itself without forwarding. The app then keeps to its own figures: a pattern score is computed on the app's computer, and the tilt batch computes the design there or reports it, as its compute setting says.
