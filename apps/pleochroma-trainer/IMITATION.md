# Imitation objective and replay

See [active built-in revisions](THROUGHPUT_DIAGNOSTICS.md#active-built-in-revisions) for
the revision recorded by the current probe. The objective uses component Huber regression,
verified squashed-action regression and directions, and bounded teacher gain. `--action-coeff`
weights both action regression and rejection direction. `--cosine-coeff` weights the bounded
positive-action discrepancy. `--gain-coeff` weights gain regression. The sensitivity term has
unit weight. Raw cosine and sensitivity MSE are diagnostics.

## Support and denominators

The teacher distinguishes measured coordinate slopes from observed behavior. A fresh search
records a verified improvement when available. If there is no winner, a policy rollout can
provide separately measured evidence. A measured action that improves supplies a positive
target. A measured rejection supplies a one-sided abstention preference. Missing proposals
stay masked. The gain target continues to describe the bounded teacher search.

| Term | Support | Contribution and denominator |
| --- | --- | --- |
| Component sensitivity Huber | Finite, measured slopes on free, mobile tiers, with magnitude greater than 1e-4 points per degree | Huber with knee 1, averaged over supported components and tiers in each row, then over supported rows |
| Verified action Huber | Finite positive action targets on free, mobile tiers, including verified stationary coordinates | In squashed action units, average moving and stationary coordinates separately, then average the nonempty groups. Average over rows having positive action support |
| Positive direction | Verified action with nonzero squared norm on its supported coordinates | For squashed prediction `a` and target `y`, average `||a-y||² / max(1, ||a||² + ||y||²)` over supported rows. Positive rescaling has its minimum at the actual target |
| Rejected direction | Measured rejected proposal `v` with squared norm above 1e-12 after the same action mask | Square `max(0, a·v - ||v||²/2)` and divide by `||v||²` times the count of moving coordinates. Average over supported rejected rows. Zero, orthogonal actions and movements below the bisector have no penalty |
| Teacher gain Huber | Finite gain with magnitude greater than 1e-3 points | Huber with knee 1, averaged over supported gain rows. A bounded search miss contributes no gain supervision |

The source targets are squashed with tanh. Positive and rejected action terms have separate
row denominators before their sum is weighted. Diagnostic sensitivity MSE averages all
supported entries. Raw cosine uses verified actions above the squared-norm threshold of
1e-12. Zero-prediction baselines `zero_loss`, `zero_sens`, `zero_action` and `zero_gain`
run the same formulas with zero predictions and the same masks and denominators. A baseline
match is a diagnostic to interpret with support counts and held-out scores.

The learner counts support across the entire logical mini-batch. Host label support and
device action support use the same target rules and the device computes direction norms in
the same arithmetic as the loss. Zero coefficients make their terms inactive. When every
enabled term lacks support, no Adam step is applied. Existing moments, weight decay, update
counter and learning-rate schedule do not advance. A supported term with exactly zero error is
a real observation and can advance Adam. Replay admits reusable supervision only after any
valid measured rollout evidence has been attached. A row useful under another coefficient
setting can remain in replay even when it supplies no enabled term in the current update.
Run statistics distinguish retained labels, support and applied updates.

## Recovery and comparison

| Saved objective revision | Historical change |
| --- | --- |
| 1 and 2 | Historical objective and action aggregates. Compare with figures recorded under the same revision. A missing legacy field decodes as revision 1 |
| 3 | Component Huber began averaging per supported sample after averaging its supported entries |
| 4 | Measured rejected proposals train the one-sided abstention direction term |
| 5 | Flat slopes and bounded-search-miss gains were removed from support. Optimized terms gained zero-prediction baselines |
| 6 | Only batches with supervision for an enabled term can advance Adam. Direct slicing uses logical-batch divisors for independently masked terms |

For an otherwise compatible imitation recovery, revisions 1–5 migrate to the active
objective. Recovery retains model weights, optimizer moments and compatible replay, and
records the objective migration warning. Each saved generation records the active objective
and preserves the accumulated warning history. Resuming that generation does not emit a new
warning for the same migration. Previously recorded losses and update counts retain their
historical meaning. The future batch masks, gradients, applied steps and learning-rate
progress can differ even when the restored optimizer state agrees. An explicitly saved
revision 0 or a revision newer than the active objective is refused for imitation resumes.
Compare certified endpoints across revisions.

An objective-only migration can reuse compatible rows. A changed environment route or
contract can invalidate every derived replay label, the slot label caches and oracle references.
`--relabel` is invocation-specific permission when stored labels would be discarded.
Historical custom line searches whose old action targets assumed unit scale clear those
action and gain targets and keep compatible derivative labels. See the [recovery guide](README.md#progress-artifacts-and-checkpoints)
for retained state and the separate validation identities. A model-only warm start begins with
fresh optimizer, replay and RNG.

## Source tensors and replay memory

One physical upload uses at most 32 MiB (33,554,432 bytes) for planned source tensors.
At tier bucket `T` and padded row count `R`, the accounted payload is
`R × E × (3781 + T × (384 + 2 × 7 + 3) + 3)` bytes. `E` is the larger of the
4-byte host float and the device float size. This includes globals, tier features, observation
masks, every target/mask and row metadata. The shape calculation is checked. An overflowing
layout or a single row that exceeds the budget fails before sampling or source allocation.
A tail rounds up to a power of two only when the padding fits. Padded rows and tiers have
zero masks and contribute no support. The support pass uploads action columns separately,
and source slices release handles and synchronize before another slice is uploaded.

For layout 7 at f32 and 128 tiers, a row is 220,448 bytes. A 256-row mini-batch would need
56,434,688 bytes (about 53.82 MiB) in one upload. Capacity is 152 rows, so the learner sends
152 real rows and then 104 real rows padded to 128. Planned payloads are 33,508,096 and
28,217,344 bytes. Every real row still contributes to the same logical update in sampled
order. Gradients accumulate over slices using the logical denominators, with clipping and
Adam applied at the logical update boundary. Arithmetic reduction order can differ.

Host replay separately obeys the `--label-capacity` row limit and `--label-memory-mib`
(default 512 MiB) accounted payload limit. Compact rows retain only real tiers. For bounded
updates, the deterministic snapshot selection is capped by the available rows, permitted
draws, 65,536 rows and a 64 MiB snapshot rule based on the largest retained row width.
Selection and learner indices also have checked accounting under the bounded reservation.
For `--updates-per-round 0`, a single immutable read lease keeps the whole replay population
and its order for the full epochs, including tails, with learner order indices budgeted
before publication. The lease shares the original compact payload. Rollout can proceed
with the last installed policy until a replay mutation has to wait for the lease.
That wait is reported as update waiting and lies inside the rollout span on the phase
timeline. Use independent iteration wall time for rates. Recovery staged over a live
instance can temporarily retain both the old and restored populations.

The 32 MiB limit applies to one source slice and is separate from replay, snapshot indices,
rollout buffers, model and optimizer state, in-flight gradient accumulation, activations,
allocator reservation, process RSS and geometry/optical scratch. Direct slicing has no
dedicated device gather or index payload. For a memory capture, set
`PLEOCHROMA_IMITATION_MEASURE_MEMORY=1` and inspect the imitation stages. The planned peak
is `max_source_tensor_bytes`. The `memory` measurements report sampled device live and
reserved bytes when provided by the backend, one parameter gradient-set payload, a sampled
forward device increase, and Linux process RSS high water when available. Forward growth
includes intermediates and is an estimate of memory held by the forward graph. The gradient
payload excludes concurrent accumulators and backward intermediates. Device peaks between
samples can go unobserved, and process high water includes earlier allocations. Instrumented
phase synchronization changes timing. Record ordinary throughput separately on the same hardware.
