# Projection certification and caches

The [active built-in revisions](THROUGHPUT_DIAGNOSTICS.md#active-built-in-revisions)
identify the environment math and contract. The original CPU meet-preservation gate
certifies accepted candidates, including original junctions, topology, girdle, shape,
displacement and requested limits. Scoring and adoption remain separate. Named, derived
and dimensional authoring still uses the CPU solver to generate candidate planes.

## Screens and bounded recovery

CUDA supplies residual rows for corrected candidates. The correction solver uses damped
box-constrained QR and can release a previously pinned bound. Only a proven refutation
can skip the original gate. The optional interval screens require exact production candidate
planes and authoritative baseline, support and slack data. A determinant interval touching
zero, unavailable rows, metadata/plane disagreement or uncertain arithmetic keeps the
candidate eligible for the original gate. The old residual screen using the original
basis determinant was removed from gate decisions. A receding residual or a possible witness
supplies no certificate.

The arrangement proof checks whether any enclosed intersection of three candidate planes can
witness each original junction. It encloses the rounded production triple solve. Only proven
absence of a required witness can refute the candidate. A possible witness requires the exact
gate. Work is capped at 256 planes, 32,768 triples and 1,048,576 worst-case support checks per
candidate, with separate accounting for the witness pass. The pass also stops within an episode after
64 proofs if the refutation rate falls below 1 in 32, recorded by
`arrangement_unproductive_bypasses`. A candidate outside the proof budget goes to the
original gate. Runtime failure or cancellation is returned independently from a projection miss.

Line search processes ordered fractions in bounded groups, tests improving candidates,
and defers unrefuted candidates that fail to reduce the residual. Each exact authored state
enters the deferred queue at most once per correction request. At a stall, deferments are
sorted by ascending squared residual norm, retaining encounter order for ties. The projector
visits up to four and stops at the first successful certificate. Every iterate is gated
when it becomes current: the seed, each improving line trial, and each deferred trial that is
visited. If the cap leaves trials unexamined and no deferred candidate succeeds, the request
reports `deferred_budget_exhausted`, which conveys an incomplete search. Terminal
certification otherwise reuses the terminal iterate's recorded refusal and never runs a new
gate.

| Diagnostic | What it counts |
| --- | --- |
| `line_trial_gates_deferred` | Unique unrefuted line trials deferred within requests |
| `line_trial_gates_avoided` | Line-trial gates skipped after an interval refutation |
| `gpu_prefilter_refusals` | Interval-refuted candidates bypassing an original gate, beyond just the line-trial phase |
| `cpu_gate_calls` and gate phase `deferred_trial` | Original CPU gates actually run on deferred candidates. Possible witnesses and exact cache hits can change the number of real calls |
| `original_gate_refusals`, `requested_limit_refusals` | Refusals at the original gate and the separate requested-limit checks |
| `deferred_trials_uncertified` | The deferred tail left unexamined by the cap after the visited candidates failed. An early successful certificate returns before this counter increments |
| `projection_miss_reasons.deferred_budget_exhausted` | Whole requests ending with unexamined deferred trials and no accepted terminal candidate |
| `residual_screened_gates` | Historical field, fixed at zero now |
| `arrangement_refusals`, `arrangement_witnessed`, `arrangement_uncertain`, `arrangement_capacity_bypasses` | Outcomes of optional arrangement proof work. A witness, uncertainty or a budget bypass keeps the original gate |

Example from the host fixture `a_stalled_request_certifies_at_most_the_capped_number_of_deferred_trials`.
Five exact trials remain deferred. The four lowest residuals are visited and all four
call and fail the original CPU gate. Zero are proof-refuted and zero are certified.
The fifth is unexamined, so the uncertified count is one. The terminal state already has
a refusal, leaving the full request budget-exhausted. In the exhaustive control the fifth
gets the original gate and succeeds, demonstrating the difference between the bounded
result and an impossibility proof.

## Exact cache eligibility

Each projection belongs to an immutable episode baseline and solver policy. A certificate
applies only to its exact candidate and gate context. The CPU fallback cache owns at most
16 independently certified successes per move space. Its owner binds the episode baseline,
solver contract, fixed policy, hinge set, scope and configured limits. Its key includes the
ordered native proposal and bitwise state, effective angle box, step limit and movement
contract. A new service attachment invalidates the association. New episodes and revised
identity naturally start with empty caches. Parent-specific limits and mobility are checked
again on every hit. Explicit final and restore certification remain independent.

| Outcome | Exact reuse |
| --- | --- |
| Native exact positive | Reuse the matching candidate certificate after required constraint checks |
| Stable negative | Cache a classified deterministic refusal of that exact candidate, or an exact completed proof refutation. Only `invalid_seed` is eligible in the separate whole-request negative cache |
| Unsupported network | Routes to the original CPU projector. Its independently certified exact positive can enter the fallback cache. The route itself confers no eligibility |
| Unsupported or unencodable proposal key | CPU fallback cache bypass. Accounting records `unencodable_proposal` when the key cannot be encoded |
| CPU fallback refuses or cannot certify a returned result | Bypass with `uncertified_refusal` or `uncertified_result`. A CPU search's last error proves no stable negative |
| Parent-request limits disallow the result | Refuse that use and account for `request_limits` |
| Inconclusive or bound exhausted | No negative whole-request reuse. Preserve the actual reason, including deferred exhaustion |
| Cancelled, unclassified gate or runtime/service failure | Bypass reuse and preserve the original failure. Check service liveness before work and publication |

Inspect `cpu_fallback_by_reason.unsupported_network` for real `calls`, successful/refused
CPU completions, `cache_lookups`, `cache_misses`, `cache_eligible_results`,
`cached_successes`, evictions, invalidations and bypass reasons. `cached_refusals` stays
zero for CPU fallback. `fallback_cache_certification` records the independent original-gate
phase for a CPU fallback success before it can be reused. Native gate and whole-request
hits have separate counters. Cache use preserves exact identity, independent certification
and live service checks. Timing counters sum host service intervals and can exceed elapsed
wall time when requests overlap.

Historical A100 measurements covered earlier arithmetic and corpus conditions.
Use the [paired probe](THROUGHPUT_DIAGNOSTICS.md) on preserved inputs to compare refusals,
accepted candidates, elapsed phases and cache work on the target device.

## Tested coverage and unexplored cases

Host CPU tests cover the bitwise plane and proof-metadata helpers (`same_plane_bits`,
`same_proof_metadata`), the terminal refusal path that reuses the recorded rejection without a
second gate, and the bounded deferred-certification cap with its counters and the exhaustive
control. Every iterate is gated when it becomes current, so "accepted solely on the final
iterate" is not a production path.

The interval precheck's refuting (`possible == false`) path and the wiring that withholds
`limits` from the residual batch on plane or metadata disagreement are exercised only by
CUDA-gated ignored tests; execution on the device is outside the default covered run. The
optional arrangement proof is likewise verified only by CUDA-gated device tests. Both remain
unexplored in the default CPU test run.
