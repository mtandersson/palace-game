# Training a neural-network Palace bot with reinforcement learning

Goal: a "Learned" opponent that beats Hard over duplicate deals, by a margin
outside the confidence interval, using only what `Observation` exposes.

First target: **House, 3 cards per row**, with the archived "deep" opening
arrangement for both seats (`hard_bot::two_seat_deal`). Other sizes and
Standard come later, as rule features in the input. Learning the setup
phase is a separate, later policy.

**Decision (2026-12-17):** setup stays out of scope for now. Training,
evaluation and the eventual Learned opponent use Hard's "deep" opening
arrangement for setup. Only play is learned. See M6.

## Quick start

```sh
nix develop .#rl -c rl/build.sh          # build the PyO3 extension
nix develop .#rl -c python rl/smoke.py   # random + untrained-net throughput
cargo run --release --no-default-features --bin palace-rl-bench   # Rust-only baselines
```

Behaviour cloning (M2), visualisation and timelapse:

```sh
nix develop .#rl-rocm -c python rl/train_bc.py --name bc-medium   # GPU (AMD, ROCm)
nix develop .#rl -c python rl/train_bc.py --name bc-medium        # CPU
nix develop .#rl -c tensorboard --logdir rl/runs                  # http://localhost:6006
nix develop .#rl -c python rl/timelapse.py rl/runs/bc-medium      # GIF of the network taking shape
```

`nix develop .#rl` is a headless shell with CPU PyTorch, NumPy,
TensorBoard, Matplotlib, ffmpeg and the Rust toolchain. `.#rl-rocm` is
the same with PyTorch built for ROCm (x86-64 Linux only). Nothing is installed
globally. The extension is copied to `rl/palace_rl/_native.so`
(ignored by Git).

## Architecture

| Piece | Where | Notes |
|---|---|---|
| Rules engine, opponents | `src/lib.rs`, `src/bot*`, `src/hard_bot*` | single source of truth |
| Encoders + batched env | `src/rl.rs` | std threads, no new deps |
| Python bindings | `rl/palace-py` (PyO3 0.27) | f32 buffers as bytes → NumPy |
| Python package | `rl/palace_rl` | `VecEnv`, `Batch`, `StepResult` |
| Training scripts | `rl/*.py` | M2 onward |

### Inputs (`OBS_DIM` = 121)

Suits never matter for the rules, so the network sees **rank counts per
zone** rather than 52 individual cards. That makes it 4× smaller and lets
it generalise across suits for free:

- 7 zones × 13 ranks (count / 4): own hand, own face-up, opponent face-up,
  pile, cleared, opponent cards known to be in hand, cards not seen yet.
- The top of the pile (one-hot rank or empty), how many of that rank are
  on top (for four-of-a-kind), and the sizes of the pile, stock and cleared
  cards.
- Hand, face-down and face-up counts for both players; which zone the
  player is in; House flag; deal size.

*Why not 52 inputs that each hold a number for "where the card is"?* One
number per card makes the network treat locations as a scale ("pile" lying
between "hand" and "stock"), which is meaningless. The correct form of
that idea is one-hot: 52 cards × ~8 locations = 416 binary inputs. That
works, but since suits are irrelevant the rank-count form carries the same
information in 91 inputs. Card→location also misses things that matter:
the order of the pile, hidden counts and whose turn it is. Those are added
explicitly.

### Actions (`ACT_DIM` = 43): score each legal move

The legal menu changes every turn (up to ~160 entries, on average ~12).
Each legal action is described by what it does (kind, ranks played, rank
left on top, count, straight, empties zone, blind slot). The network
encodes the state once and gives every action a score; a softmax runs over
the legal ones only. Suit-equivalent menu entries get identical features
and therefore equal scores. Batches use CSR offsets: rows
`offsets[i]..offsets[i+1]` are env `i`'s menu.

### Privileged critic (`PRIV_DIM` = 93, training only)

Exact rank counts of every concealed zone. The value head may read it
during training (asymmetric actor-critic); the policy never does. A test
swaps a concealed opponent hand card with a stock card and checks that the
policy features do not change.

## Measured (16 threads, this machine)

| Matchup (duplicate deals) | games/s | result |
|---|---|---|
| random vs random | 3,500 | 50%, many 1000-ply truncations |
| easy vs easy | 19,000 | 50%, ~65 plies/game |
| easy vs random | 11,000 | easy 99.2% |
| medium vs easy | 1,950 | medium 66.6% ± 3.3 |
| hard vs medium | **7** | hard 67.5% ± 14.5 (40 games) |

- `VecEnv` with full encoding: ~457k decisions/s in Rust and ~375k/s
  through Python.
- An untrained 256-wide network choosing moves in Python: ~55–65k
  decisions/s, about 1,100 games/s against Easy.
- Hard is far too slow to train against. Use it only for evaluation. Medium
  and Easy are cheap enough to be training opponents.

## GPU

This machine has an AMD Radeon (Navi 32, gfx1101) plus the Ryzen iGPU.
`/dev/kfd` is accessible, so PyTorch can use the Radeon through **ROCm**.
CUDA is NVIDIA only. nixpkgs has `python3Packages.torchWithRocm` in the
binary cache (5.6 GiB download, 13.9 GiB unpacked). The plan is a separate
`nix develop .#rl-rocm` shell, so the default `.#rl` stays small. Training
code uses `torch.device("cuda" if torch.cuda.is_available() else "cpu")`,
because ROCm PyTorch exposes the GPU through the `cuda` API.

How much it helps depends on the phase:
- **Generating games:** the rules engine runs on the CPU. With these small
  networks (~100k parameters), one move-picking batch is cheap, and copying
  it to and from the GPU every step can cost more than it saves. CPU is
  likely as fast or faster here.
- **Gradient updates** (PPO epochs over large batches, behaviour cloning):
  the GPU helps, more so as the network grows (wider layers, a history
  model, attention over events).
- A common split: generate games on the CPU, train on the GPU, and sync the
  weights after each update.

Decide by measuring. Time both devices on M2/M3 before committing to one.

## Milestones

| # | Deliverable | Done when | Status |
|---|---|---|---|
| M1 | Batched env, encoders, PyO3 bindings, speed test | games/s measured from Python | **done** |
| M2 | Copy Medium (behaviour cloning) | copied bot ≈ Medium on duplicate deals | in progress |
| M3 | PPO self-play + opponent pool + privileged critic | clearly beats Medium | |
| M4 | Strength: league, longer runs, net-guided search | beats Hard > CI | |
| M5 | `LearnedBot: Bot` in the app (pure-Rust MLP, `include_bytes!`) | "Learned" opponent ships | |
| M6 | (Deferred) learned setup: score candidate final arrangements, reward = game result | beats "deep" setup on duplicate deals | later |

M2 data comes from `rl::collect_expert`: Medium-vs-Medium games played in
Rust. Every decision is recorded with Medium's choice and the final result.
With `--explore` (default 0.1), a random legal move is sometimes played
instead, still labelled with Medium's choice, so the data also covers
positions Medium itself would never reach. Every epoch uses fresh seeds,
so there is no fixed dataset to overfit.

## After Hard: self-play phase

Agreed 2026-12-17. Medium and Hard are weak yardsticks, so once Hard is
beaten:

1. Train mostly against the bot itself and its pool of past versions. Keep
   a small share of Medium and Easy games only as a check against
   forgetting.
2. Measure progress on a ladder of our own checkpoints. Each new best
   plays the previous best over 4,000 fresh duplicate deals, and only a win
   above 50% + the margin of error counts.
3. Stop when three runs in a row bring no checkpoint that clearly beats the
   previous best.
4. Then put the bot in the app (M5), so it can be tested against human
   players.

## Training method

1. **Behaviour cloning** from Medium (cheap, ~2k games/s) gives a sane
   starting policy and tests the whole pipeline.
2. **PPO with an opponent pool.** Self-play against the current network
   and saved past versions, plus Easy/Medium. Reward +1 win, −1 loss,
   0 draw, with no reward shaping. Shared-policy self-play: each seat's
   transitions are its own trajectory, and the final reward goes to both.
3. **Optional:** use the network's move scores and win estimate to guide
   the existing search over possible card distributions in
   `hard_bot/search.rs`.

## Evaluation

Duplicate deals (each seed twice, seats swapped), win rate with a 95%
confidence interval, against Easy, Medium, Hard and saved past versions. A
fixed test-seed range never used in training. Watch the draw rate, because
the bot may learn to steer toward repetition draws.

## Visualising training

Everything is logged per run to `rl/runs/<name>/`, so runs can be compared
afterwards.

1. **TensorBoard** (`tensorboard --logdir rl/runs`):
   - scalars: win rate vs Easy/Medium/Hard, rating against past versions,
     policy and value loss, entropy, KL, draw rate, game length
   - histograms of the weights, gradients and activations of every layer
     over time
   - Projector: state embeddings coloured by game phase or by the value
     estimate.
2. **A live "network growing" dashboard.** A small local page that re-reads
   the latest checkpoint every few seconds:
   - The network drawn as a graph, with edge colour and thickness showing
     each weight's sign and size, animated across checkpoints, so you can
     watch structure form out of noise.
   - **First-layer heatmaps arranged as zone × rank** (the inputs are
     rank counts per zone, so these are readable). For example, how much
     "tens in my hand" or "aces in the pile" drive each hidden unit.
   - A fixed set of reference positions with the move probabilities and
     win estimate shown as bars, replayed per checkpoint, so you can see
     what the bot has learned to prefer.
3. **Timelapse export.** Matplotlib renders each checkpoint to a frame,
   assembled into a GIF or MP4 of the weights and reference-position bars
   evolving.
4. If "grow" should be literal: a run can start small and widen the
   network mid-training with function-preserving expansion (Net2Net), and
   the dashboard shows the new units appearing.

## Risks

- **Leaking hidden information:** the policy reads `Observation` only. The
  privileged features are used in training only. There is a test.
- **Python ↔ Rust overhead:** encoding happens in Rust and arrays cross as
  flat buffers.
- **Hard is slow:** evaluate against it with a few hundred duplicate games
  and accept a wider confidence interval, or run evaluation in the
  background.
- **Draws:** watch for the bot drifting into repetition draws. Truncation
  at 1000 plies only guards against loops.

## Standard

From a worktree with champion 18 copied to rl/runs/standard/base.pt, run
`nix develop .#rl-rocm -c bash rl/standard.sh`. This builds the extension,
checks the Standard environment, trains with --rules standard, and evaluates
half-precision exports in Rust. Keep the same base and run directory to
resume completed rounds. Use a fresh directory for a new experiment.

Each round trains a fresh critic with 15 warmup updates and fine-tunes the
current champion for 400 updates including warmup. Both seats use the desktop
Standard deal with player Auto draw. The learner sees both seats over time.
The last three champions join the opponent pool. Each gate uses 2,000 new
deals played both ways per opponent. Promotion requires a positive margin
against the incumbent and no significant loss against either predecessor.
Stop after two consecutive misses or ten rounds.

The final comparisons use 5,000 new deals played both ways against Easy
and the built-in House model separately. Draws count half, including games
truncated at 1,000 plies. For each comparison, the margin is 1.96 times
the standard error of the per-deal mean scores. Only a lower bound above
50% in both comparisons qualifies the export for inclusion in the game.

### Standard training with threefold repetition and table moves

Copy the previous Standard champion's full PyTorch checkpoint to
`rl/runs/standard/threefold/base.pt`. Set `PALACE_STANDARD_TABLEBASE`
to the regenerated Standard packed file or use the game's local default.
Run `nix develop .#rl-rocm -c bash rl/standard.sh --table`.
The runner exports the baseline, keeps its own checkpoints, and uses
fresh training seeds 101–110. The release model changes only after
passing the final paired comparisons against Easy and the House network.

During rollouts both neural seats follow covered recommendations. Only
unforced choices enter PPO updates. The outcome of the played game,
including the effects of table moves, supplies the return. Threefold
repetition counts as a draw. Only nonterminal games at 1,000 plies incur
the stall penalty. In paired tests, both neural competitors get the same
Standard table and Easy retains its usual policy. The benchmark reports
candidate table moves, repetition draws and truncations separately.
