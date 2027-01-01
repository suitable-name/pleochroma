# pleochroma-dispatch

Sample-range scheduling for pleochroma render lanes.

`pleochroma-dispatch` is the scheduler a render coordinator runs: several backends
("lanes" — a joined remote worker, the coordinator's own CPU/GPU, anything
implementing `WorkerLane`) contribute disjoint absolute sample ranges to **one**
image, and their per-chunk radiance sums are merged into one buffer with an exact
sample count. It holds no networking, no GUI and no GPU code; it depends only on
`pleochroma-net` (for `SceneState`, the `messages::LostLight` count of what a chunk lost,
and the `radiance::shuffle::is_valid_sample` test the merge applies) and `glam`, so both
the worker binary and the desktop app can link it.

## Why merging by plain addition is sound

A path sample is identified by `(global_pixel_index, absolute_sample_index)` and
nothing else, on every backend. Any set of backends tracing **disjoint** sample
ranges of the **same scene at the same resolution** therefore merges by per-pixel
addition, divided by the total count. Disjointness is the whole correctness
guarantee, and `SampleCursor` provides it by construction for fresh claims only: a
range given back to it must be one the caller holds and gives up once.

## Main types

- **`SampleCursor`** — the atomic claim point handing out disjoint sample ranges.
- **`WorkerLane`**, **`ChunkResult`**, **`SampleRange`** — what a lane is, what it
  is asked to trace and what it returns; `WorkerLane::chunk_merged` is the merge-time
  hook that lends a lane the buffer the merger accepted.
- **`RateModel`**, **`ChunkPolicy`** — per-lane throughput calibration and chunk
  sizing (`ChunkPolicy::fixed` for a timing-independent partition).
- **`LanePool`** / **`PoolConfig`** — N lanes against one cursor for one image epoch,
  with failure reclaim, backoff, retirement, cancellation and `PoolEvent`s. Its
  documentation holds the run loop, the waiting rule, the panic rule and the progress
  rule of a full parked-bytes budget.
- **`Merger`** — the deterministic merge of chunk sums (see below).
- **`CancelToken`** — a cloneable cancellation flag; `mirror()` pushes it into an
  `AtomicBool` of the caller (`CancelMirror`).

## Determinism

Chunks finish in whatever order the lanes finish them. `Merger` does not add them on
arrival; it folds them **in ascending `first_sample` order**, parking early arrivals
until the chunk at the frontier comes in. For a given partition of the range into
chunks, **given the own sum of each chunk**, the merged buffer is therefore
bit-identical no matter which lane traced which chunk or in which order they finished.
The partition itself depends on measured rates unless `ChunkPolicy::fixed` is used (and
no lane fails), and the own sum of a chunk depends on the backend that traced it
(different backends are never bit-identical to each other: GPU `fma` fusion), so with
lanes on different backends which lane traced which chunk changes the bits.

## Who uses it

- **`apps/pleochroma-worker`'s coordinator** (`serve`) — fans a viewer's render or
  final-image request out as a `LanePool` job over joined workers plus its own lane,
  forwards each merged chunk to the viewer's emitter from `WorkerLane::chunk_merged`,
  and emits the `Merger`'s result. It also uses `SampleRange` for the sample shares of
  a request and its viewer contribution.
- **`apps/pleochroma-cut`** — its live render loop's sample cursor
  (`bridge::sample_cursor`) is this crate's `SampleCursor`; its export and live-view
  lanes take `DEFAULT_MAX_CHUNK_SAMPLES` as their chunk ceiling, and its sizing of
  live-view chunks and its rate measurement use the crate's rate functions
  (`ChunkPolicy`, `RateModel`, `marginal_rate`).

## Testing

```
cargo test -p pleochroma-dispatch
```

Every unit test module is a separate file next to its module (`lane/tests.rs`,
`cancel/tests.rs`, `sample_cursor/tests.rs`, `rate/tests.rs`, `merge/tests.rs`,
`pool/epoch/tests.rs`, `pool/lane_loop/tests.rs` and the folder `pool/tests`), and
`doc_tests.rs` pins the published contract text; the pool tests drive fake lanes, so no
network or GPU is needed. `tests/rules.rs` runs the source-tree rules over the crate.
`benches/merge_fold.rs` is a `divan` benchmark of the per-chunk fold; it shares its
scenario with the unit tests through the `bench-support` feature, so it runs with
`cargo bench -p pleochroma-dispatch --features bench-support --bench merge_fold`.
