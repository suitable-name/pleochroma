//! CLI usage and the scheduling contract shown to users.

/// The text printed by `--help` and after a usage error.
pub const HELP: &str = "\
pleochroma-trainer-cli: training of the Pleochroma cut optimizer / retarget policies

USAGE:
    pleochroma-trainer-cli [OPTIONS]

OPTIONS:
    --mode <optimizer|retarget>   Task to train (default: retarget)
    --tier <s|m|l|xl|xxl>         Model size tier (default: m)
    --device <cpu|gpu|wgpu|cuda|auto>  Compute backend; 'gpu'/'wgpu' selects WGPU, 'cuda' selects
                                  native CUDA (requires --features cuda, no fallback), and 'auto'
                                  tries WGPU then falls back to CPU with a warning (default: auto)
    --algo <imitation|ppo>        Training algorithm: 'imitation' labels the states of its own
                                  rollouts with finite differences and regresses the network onto
                                  them; 'ppo' is the reinforcement-learning baseline
                                  (default: imitation)
    --iterations <N>              Total iterations of a new run (default: 100)
    --workers <N>                 Parallel environments, 1-1024 (default: 3 x the core count)
    --batch-size <N>              Environment steps per iteration, 16-4096 (default: 256)
    --mini-batch <N>              Mini-batch size of both algorithms, 8-1024, not above the batch
                                  size (default: 256 for imitation, 64 for PPO)
    --epochs <N>                  Epochs per round (imitation, default: 2) or per iteration (PPO,
                                  default: 4), 1-16; imitation uses epochs only with
                                  --updates-per-round 0
    --updates-per-round <N>       Imitation: optimizer updates per round, each on a mini-batch
                                  drawn from the aggregate, so a round costs the same however full
                                  the aggregate is; 0 = the old behaviour, --epochs full passes
                                  over the whole aggregate, 0-100000 (default: 64)
    --validation-designs <N>      Held-out designs in the fixed validation subset, 1-64 (default: 16)
    --validation-every <N>        Validate every N iterations (and after the last), 1-1000
                                  (default: 10)
    --label-every <N>             Every N-th rollout sample is labelled with measured sensitivities
                                  and oracle step, 0-64; 0 = no labels, which imitation refuses
                                  (default: 2 for imitation; 0 for PPO, whose loss does not use them)
    --label-h <X>                 Probe size of the labels in degrees, above 0
                                  (default: the step limit)
    --label-memory-mib <N>        Host replay payload budget in MiB (default: 512).
    --label-capacity <N>          Maximum replay rows, 1-1000000 (default: 50000); also capped
                                  by the host replay memory budget
    --explore-std <X>             Exploration noise on the policy mean in imitation rollouts,
                                  pre-squash units, 0 or more (default: 0.3)
    --max-rejected-steps <N>      Imitation training: restart an episode after N consecutive
                                  rejected steps; 0 disables this limit (default: 8).
                                  Evaluation and PPO keep their normal episode limits.
    --line-search <a,b,c>         Positive step scales tried in order until the first acceptance
                                  (default: 1,0.5,0.25). A single search tries scales serially.
                                  Rollout slots and independent teacher probes may run in parallel.
                                  Logical counts cover scales attempted through the first acceptance,
                                  or all scales on rejection. Scorer calls count only evaluations
                                  physically executed and may be zero for early refusals or reuse.
    --objectives <balanced|presets|mixed>
                                  How episode objective weights are drawn: default weights, all
                                  seven presets (including tone), or presets 70 % plus random
                                  weights 30 % (default: mixed)
    --same-material-frac <X>      Share of retarget episodes targeting their sampled source
                                  material, 0 to 1 (default: 0.25; authored sources are preserved)
    --imitation-lr <X>            Imitation peak learning rate, decayed linearly over the run's
                                  updates: iterations x updates-per-round, or, with
                                  --updates-per-round 0, the updates a full aggregate allows
                                  (default: 3e-4)
    --cosine-coeff <X>            Weight of bounded direction discrepancy, 0 or more
                                  (default: 0.5)
    --action-coeff <X>            Weight of moving/stationary balanced action Huber loss (default: 1)
    --gain-coeff <X>              Weight of the gain-regression loss term, 0 or more
                                  (default: 0.1)
    --max-grad-norm <X>           Imitation: cap of the global gradient norm before each optimizer
                                  step, above 0 (default: 1)
    --weight-decay <X>            L2 weight decay of the shared Adam optimizer (applies to both
                                  algorithms), 0 or more (default: 0 = off)
    --lr-floor <X>                Floor of the learning-rate decay as a fraction of the peak rate,
                                  from 0 to 1 (both algorithms; default: 0 = decays to zero; 0.1
                                  keeps the late updates of a run alive)
    --lr <X>                      PPO peak learning rate, decayed linearly toward --lr-floor
                                  times the peak over the run
                                  (default: the built-in PPO value, shown in the banner)
    --max-step-deg <X>            Step limit per tier and step, in degrees, above 0
                                  (default: the environment's own, shown in the banner)
    --entropy-coeff <X>           PPO entropy bonus coefficient, 0 or more
                                  (default: the built-in PPO value)
    --seed <N>                    Seed of sampling, shuffling and initialisation (default: 42)
    --max-tiers <N>               Skip designs with more tiers, 1-128 (default: 128)
    --design-dir <PATH>           Load ASC and native PSDD files from this directory
    --include-library            Also load the library when --design-dir is provided
    --no-corpus                   Train on the first train design only
    --no-spectrum                 Use one fixed target material instead of the whole spectrum
    --target-material <NAME>      Fixed target with --no-spectrum (default: Diamond)
    --eval-test                   Evaluate on the held-out test split at the end
    --eval-fidelity <fast|full>   Optics used for --eval-test; full performs the tilt sweep and
                                  skips the oracle pass (default: fast)
    --train-fidelity <fast|full>  Scoring fidelity for training rollouts and teacher labels (default: fast)
    --full-fidelity-frac <X>     Share of fast-mode episodes using Full tilt labels, 0 to 1
                                  (default: 0; full mode always uses Full; Full evaluates 724 poses)
    --validation-fidelity <fast|full>  Diagnostic rollout fidelity (default: fast). Best weights use the default Fast rollout and certified Full endpoint score.
    --objective-sweep            Evaluate fixed held-out designs under all seven named presets (default: off)
    --classical-baseline <N>     Also run public coordinate optimization per design; budget is nominal and one candidate pair may exceed it (1-4096; default: off)
    --fixture                     Train on the built-in concave fixture instead of the library
    --no-update-check             Do not ask GitHub for a newer release. Without it, a newer
                                  release is named in one info line on standard error when the
                                  run ends (never on standard output); the variable
                                  PLEOCHROMA_NO_UPDATE_CHECK (any value) does the same
    --resume <RUN>                Continue the latest complete recovery snapshot of RUN; restores
                                  configuration and state. Only --device, --save-every,
                                  --imitation-lr, --max-grad-norm and --relabel may be added; each
                                  applied override is printed. --lr-floor and --weight-decay are
                                  part of the recovery identity and can never override a resume
    --recover-generation <NAME>   With --resume: select a verified generation when the pointer is missing
    --fork-stats <PATH>            With a copied run: remap telemetry and all related outputs
    --fork-weights <PATH>          With a copied run: remap weights and all related outputs
    --relabel                     With --resume: accept a changed environment backend (CUDA
                                  arithmetic or device); replay labels are cleared and relabelled.
                                  Without it such a resume is refused
    --warm-start <PATH>           Start a new run from model weights; configure the new run as
                                  usual. Optimizer, replay, RNG and reward scale start fresh.
    --save-stats <PATH>           Telemetry JSON output (default: training_stats.json)
    --save-weights <PATH>         Model output and recovery name (default: <save-stats stem>.ckpt.json)
    --save-every <N>              Save stats and a numbered checkpoint every N iterations; 0 disables
                                  this cadence, but pre-validation recovery saves and final save remain (default: 10)
    -h, --help                    Print this help

The design library is found through the DIAGRAM_DB_PATH environment variable, or as
facet_diagrams.sqlite in the working directory or up to three directories above it.

Ctrl-C (SIGINT) or SIGTERM stops a run cleanly: the iteration in progress finishes and is
committed, then the CLI exits with status 130 (continue with --resume). A second one exits at
once; the last committed recovery stays valid.
";
