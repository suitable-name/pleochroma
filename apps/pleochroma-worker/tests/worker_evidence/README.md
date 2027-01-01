# Worker evidence ledger

The target `worker_evidence` holds every scenario of its source board
against a test that can run. The files, the record columns, the statuses,
the run records and the limits are those of every ledger:
`crates/pleochroma-rules/src/evidence/README.md`. Particular to this ledger:

- the package of the records is `pleochroma-worker`;
- `external` covers Windows, a GPU adapter and a fixture; a test of the `gui_screens` target
  is named as in its `CHECKS` list;
- `demands.tsv` holds the demands, among them the run kind `engines`.

## Worked example

`example.tsv` holds this record; a test of the target audits it against the tree.

| Column | Value |
| --- | --- |
| leaf | the first column of `example.tsv` |
| scenario | `hybrid-test-proves-split` |
| package, target, features | `pleochroma-worker`, `lib`, `default` |
| test | `serve::tests::render_roundtrip::a_hybrid_request_is_traced_by_both_engines_and_matches_the_cpu_image` |
| production | `apps/pleochroma-worker/src/stream_emit/tracer.rs::run_tracer` |
| assertion | `assert!(served.owners.contains(&Engine::Gpu) ;; assert!(served.owners.contains(&Engine::Cpu) ;; assert_matches_the_cpu_trace(&scene, &served.image)` |
| input | 32 samples on a Hybrid connection, split held at one half, the CPU twin as the GPU |
| expected | both engines own samples of the served picture, each sample once, and the image is the CPU trace |
| control | `test:serve::tests::render_roundtrip::an_only_cpu_request_is_traced_by_the_cpu_alone` |
| regression | a request traced by the CPU alone passes every other check and owns no GPU sample |
| status | `reviewed` |

## Sign-off

The sign-off test is ignored until the run files exist:
`cargo test -p pleochroma-worker --test worker_evidence -- --ignored`.

The run kind of this ledger:

| Kind | Observation | Shows |
| --- | --- | --- |
| `engines` | `request=ID welcome=gpu gpu=N cpu=M` of one request | both engines served it |

A scenario whose demand is `engines` also needs `engines` (or a `fault`) evidence.

## Making the run files

`bash scripts/worker_evidence_runs.sh` writes `runs/` for every configuration the reviewed
records name. With `--coverage` (an instrumented build of each configuration) it also writes the
`coverage` rows of `reached.tsv` and keeps the rows of the other kinds that stand there.

The `engines` row is entered by hand, from a run on a computer with a graphics card:
`PLEOCHROMA_REQUIRE_GPU=1 cargo test -p pleochroma-worker --lib
hybrid_gpu_and_cpu_split_sums -- --show-output` prints the observation after its assertions
held. The CPU twin of the worked example is no graphics card and gives no such row.
