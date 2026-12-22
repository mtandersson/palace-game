# RL run log

Goal: a learned checkpoint scoring ≥ 55% against Hard over ≥ 1,000
duplicate-deal games (House, 3 per row, deep setup; Hard with ≤ 8 parallel
games and no training running). Intermediate: ≥ 60% against Medium over
4,000 games.

All scores are from the learner's view: (wins + ½ draws) / games, with a
95% confidence interval. Evaluation deals (seed 2^40 upward) are never used
in training. Hard plays without the optional endgame tablebase, which is
not generated on this machine.

**Context:** Medium and Hard are not strong players, and a human might beat
them easily. Beating them is a floor, not proof of strength. Self-play
progress (scores against our own earlier checkpoints) and, later, games
against a human are the more meaningful measures.

Best checkpoint: `rl/runs/best.pt`, with its details in `rl/runs/best.json`.
All standalone evaluations are in `rl/runs/evals.jsonl`.

---

## bc-medium-cpu: behaviour cloning, 2×256

- **Settings:** Medium-vs-Medium games, 4,000 fresh per epoch, 10%
  exploration, 30 epochs, AdamW 1e-3 with cosine decay, CPU.
- **Result:** picks Medium's move 98.3% of the time; scores 63.5% against
  Easy and 44.1% ± 2.2 against Medium (2,000 games).
- **Analysis:** identical-looking positions with different Medium moves are
  0.03% of decisions, so the inputs are sufficient (a perfect copy could
  reach 99.99%). 89% of errors are how many of one rank to play from hand.
- **Decision:** try a bigger network.

## bc-medium-512x3: behaviour cloning, 3×512

- **Settings:** as above, 15 epochs, GPU.
- **Result:** 98.7% agreement; 64.6% against Easy; 45.2% ± 2.2 against
  Medium. Within the margin of error of the small network.
- **Decision:** copying has reached its limit. Start PPO from this network,
  because it has more room to grow.

## ppo-1: PPO from bc-medium-512x3

- **Settings:** 1,024 environments (512 self-play, 256 against the past
  pool, 192 against Medium, 64 against Easy), 128 steps per update,
  learning rate 5e-5, 3 epochs, minibatch 8,192, clip 0.2, entropy 0.005,
  λ 0.95, critic that sees hidden cards, 15 critic-only warm-up updates.
  About 5 s per update.
- **Result** (2,000 games against Medium):

  | Update | vs Medium |
  |---|---|
  | 10 | 45.2% |
  | 40 | 49.9% |
  | 60 | 52.6% |
  | 90 | 54.6% |
  | 120 | 54.5% |

  It levelled off from about update 90. The policy changed very little per
  update (KL about 0.0007, clip fraction about 0.01). Draws stayed around
  0.8%.
- **Decision:** stopped at update 125. Continue with a higher learning rate
  and larger batches.
- **Trainer change:** moves are now passed through the network's move
  layers once per distinct move (a batch has about 107 distinct moves out
  of about 540k menu entries). Game-playing overlaps with training in a
  background thread, and rollouts stay on the GPU.

## ppo-2: continue from ppo-1 update 125

- **Settings:** 2,048 environments (1,024 self-play, 512 against the past
  pool, 384 against Medium, 128 against Easy), learning rate 2e-4,
  target KL 0.02, critic continued from ppo-1 (3 warm-up updates),
  300 updates.
- **Speed:** each update handles about 226k moves in 2–3 s (about 4× the
  throughput of ppo-1). The policy now changes about 10× more per update
  (KL about 0.006–0.02).
- **Result** (2,000 games against Medium, trainer's test deals):

  | Update | vs Medium |
  |---|---|
  | 10 | 54.8% |
  | 70 | 56.1% |
  | 90 | 57.6% |
  | 150 | about 59–60% |
  | 190 | 60.1% (best.pt) |

  Draws went from about 1% to about 1.5–2%.
- **Milestone:** confirmed `best.pt` (update 190, kept as
  `rl/runs/ppo-2-best-snapshot.pt`) on **4,000 fresh deals** (seed
  2^40 + 2^30) to avoid selection bias: **61.7% ± 1.5 against Medium**
  (W/L/D 2437/1504/59). The ≥ 60% against Medium step is met.

  ppo-2 finished at 300 updates. The best checkpoint was update 290 (60.6%
  on the trainer's test deals), kept as `rl/runs/ppo-2-final-best.pt`. It
  levelled off around 60% from about update 150.

## Hard checks after ppo-2 (no training running; table generation on 6 low-priority cores)

| Matchup | Games | Score | W/L/D |
|---|---|---|---|
| Hard vs Medium (calibration) | 1,000 | **72.2% ± 2.8** | 715/272/13 |
| ppo-2-final-best vs Hard (no table) | 1,000 | **43.5% ± 3.1** | 421/550/29 |

- **Scale:** Hard is about +165 Elo above Medium. Our bot is about +83
  above Medium, which predicts about 38% against Hard. The measured 43.5%
  is somewhat better, so the strengths aren't fully transitive.
- **Gap:** 11.5 points short of 55%. Hard's extra strength comes from its
  search, which runs after a clear and in endgames with an empty stock. That
  is the same area where the copied network made most of its mistakes.
- **Ladder:** started with this checkpoint as champion 0 (`rl/gate.py`).
- **Next:** ppo-3, mostly self-play, from this checkpoint. Then the endgame
  table, both at play time and as a training cutoff, once generated.

## ppo-3: mostly self-play, from ppo-2-final-best

- **Settings:** 1,280 self-play, 512 against the past pool, 192 against
  Medium, 64 against Easy. Learning rate 1e-4, entropy 0.003, critic
  continued from ppo-2, 400 updates.
- **Progress** (2,000 games against Medium): 63.3% → 64.0% → **65.5%**
  at update 160. Against the starting network: 53.6%. With fewer Medium
  games it scores higher against Medium, which suggests the gains are
  general strength rather than exploiting Medium. Draws in self-matches are
  about 5%, so watch them.
- **Ladder gate:** update 160 (`rl/runs/ppo-3-u150.pt`, mis-named) scored
  **54.1% ± 1.5 against champion 0** over 4,000 fresh deals (W/L/D
  2058/1733/209). **Promoted to champion 1.**
- **ppo-3 finished** at 400 updates. Its best checkpoint was update 390
  with **72.1% against Medium** (2,000 games), the same as Hard's score
  against Medium. Kept as `rl/runs/ppo-3-final-best.pt`.

## Hard checks after ppo-3 (idle machine, 8 parallel games)

| Matchup | Games | Score | W/L/D |
|---|---|---|---|
| ppo-3-final-best vs Hard (no table) | 1,000 | **61.1% ± 3.0** | 575/353/72 |
| ~~ppo-3-final-best vs Hard + table~~ | 1,000 | ~~61.2% ± 3.0~~ | **invalid**, see below |

- **The table bug:** the Python extension was built without the optional
  `zstd` crate feature. The packed table opened, but no block could be
  decompressed, so every lookup silently missed: zero Hard table moves in
  1,000 games. A diagnostic test showed 556 of 556 qualifying positions
  missing without `zstd` and 556 of 556 hitting with it. The desktop app
  is not affected, because its default build includes `zstd`.
- **Fix:** the extension now builds with `zstd`, and the new table
  constructors refuse to open the table without `zstd`, so this can't fail
  silently again. Re-checks against Hard with a working table follow.

| Matchup (fixed table, 1,000 deals) | Score | W/L/D | Hard table moves |
|---|---|---|---|
| bot vs Hard + table | **61.0% ± 3.0** | 572/352/76 | 83 |
| bot + table vs Hard + table | 60.7% ± 3.0 | 569/355/76 | 79 |

- **Goal met:** ≥ 55% against Hard over 1,000 duplicate deals, even
  against Hard with the table. The table changes results by less than the
  noise, as expected from its coverage. `best.json` now records the Hard
  scores.
- **Decision:** continue with self-play (ppo-4) under the champion ladder,
  and stop once gates stop promoting.
- **Table coverage:** the table only covers positions with at most 6 live
  cards, an empty stock, and a pile just cleared by the player to move.
  That's about 0.15–0.3% of decisions, so its effect on results is small
  by nature.
- **Gate:** ppo-3-final-best scored 61.3% ± 1.5 against champion 1 and
  64.2% ± 1.5 against champion 0 (4,000 fresh deals each). **Promoted to
  champion 2.** Draws are 8.6%, but it wins far more decisive games
  (2,281 vs 1,374), so the gain isn't draw-steering.

## ppo-4: self-play with the table cutoff, from champion 2

- **Settings:** 1,536 self-play, 512 against the past pool, 96 against
  Medium, 32 against Easy. Learning rate 1e-4, entropy 0.003, 400 updates.
  `--table-cutoff`: games end at table positions with the exact table
  value, so training doesn't spend effort on solved endgames.
- **Result:** clean 400 updates. Against Medium 72.0% → **77.5%** (best at
  update 400, still rising). Against the starting network 62.5%.
- **Gate:** 60.9% ± 1.5 against champion 2, 69.7% against champion 1,
  72.0% against champion 0. **Promoted to champion 3.** Draws are 8%,
  and decisive games split 2,277 to 1,402.
- **Decision:** continue (ppo-5) from champion 3 with the same settings,
  because it was still improving at the end.

## ppo-5: continue self-play from champion 3

- **Settings:** same as ppo-4, 400 updates.
- **Result:** 400 updates. Against Medium 77.5% → **80.9%** (best at
  update 360). Against the starting network 55.2%.
- **Gate:** 54.6% ± 1.5 against champion 3, 65.7% against champion 2,
  73.6% against champion 1. **Promoted to champion 4.**
- **Against Hard + table (idle machine, 1,000 deals):** **72.2% ± 2.8**
  (W/L/D 683/240/77), up from 61.0%.
- **Warning, stalling:** gate draws jumped to 19%. In self-play, games cut
  at the 1,000-ply limit rose from 0% (champions 1 and 2) to 1.0%
  (champion 3) to **30.7%** (champion 4), with the median game length
  going from 90 to 167 plies. Training scored a cut game as a draw (0), so
  looping was a safe way out of a lost position. Decisive games still
  favour it heavily (683 vs 240 against Hard), so it is not *only* gaining
  through draws, but the trend points that way.
- **Fix (training reward only; rules and engine untouched):**
  `--stall-penalty 1.0`. A game cut at the ply limit now ends at −1 for
  **both** seats, so neither side profits from a loop.
- **Decision:** ppo-6 starts from champion 4 with the stall penalty. Watch
  the self-play cut rate (`rl/stalls.py`) and gate draws.

## ppo-6: stall penalty, from champion 4

- **Settings:** as ppo-5, plus `--stall-penalty 1.0` and critic warmup 5.
- **Against Medium:** flat at about 79–80% the whole run, no new best.pt.
  This is **plateau run 1** against Medium (Medium is close to saturated).
- **Stalling:** the self-play cut rate went 30.7% (start) → 16.6%
  (update 200) → **9.8%** (update 400). The penalty is working, but there's
  more to remove.
- **Gate (update 400):** 53.2% ± 1.5 against champion 4 (1,082 draws,
  mostly from champion 4's looping), 57.2% against champion 3, 66.7%
  against champion 2. **Promoted to champion 5** (`rl/runs/ppo-6-final.pt`).
- **Decision:** ppo-7 continues from champion 5 with the same settings to
  push the stall rate down. Training games are sampled, so loops (which
  mostly come from greedy play) are rare in training data, which is why
  this is slow.

## ppo-7: continue from champion 5

- **Settings:** as ppo-6.
- **Against Medium:** 80% → **82.4%** (update 400, new best.pt).
- **Gate (old gate, no guard):** 52.0% ± 1.5 against champion 5, with
  1,079 draws. **Promoted to champion 6** (`rl/runs/ppo-7-final.pt`).
- **Stalling came back:** 25.3% of greedy self-play games were cut at the
  ply limit. A printed game showed an exact 10-ply cycle: both players hold
  big hands, play a run, pick up, play, pick up. Greedy play from a
  repeated position repeats the same moves forever. Training samples its
  moves, so the cycle rarely happens there and the stall penalty rarely
  fires.
- **Fix: a repetition guard at play time** (`RepetitionGuard` in
  `model.py`, on by default in all evaluations and gates). When a player
  meets a position it has already seen this game, judged from its own
  observation (public information only), it samples from the policy
  instead of taking the argmax. Self-play cut rate with the guard:
  champion 4 30.7% → 2.5%, champion 6 25.3% → **0.5%**.
- **Ladder re-measured with the guard** (4,000 fresh deals each):
  champion 4 vs 3 **56.2% ± 1.5**, 5 vs 4 **52.8% ± 1.5**, 6 vs 5
  **53.5% ± 1.5**, 6 vs 3 59.1% ± 1.5, with about 8% draws. Every step is
  a real gain beyond the margin, **not draw-steering**.
- **Champion 6 vs Hard + table (guard on, idle machine, 1,000 deals):**
  **77.7% ± 2.6** (W/L/D 751/197/52).
- **Decision:** continue with ppo-8 from champion 6. Gains per run are
  shrinking (about +3 points per ladder step). Stop when a run's gate
  fails.

## ppo-8: continue from champion 6

- **Settings:** as ppo-7.
- **Against Medium:** flat at about 80–82% (the update-20 reading of 83.9%
  is noise on 2,000 games). Fresh 4,000-deal check of the final
  checkpoint: **81.4% ± 1.2**.
- **Gate (guard on):** 53.4% ± 1.5 against champion 6, 55.2% against
  champion 5, 57.2% against champion 4. **Promoted to champion 7**
  (`rl/runs/ppo-8-final.pt`).
- **Against Hard + table (idle machine, 1,000 deals):** **76.5% ± 2.6**
  (W/L/D 734/203/63), level with champion 6 (77.7%).

## Stop: three runs without gain against Medium

ppo-6 (about 80%), ppo-7 (82.4%) and ppo-8 (81.4%) are within the margin
of error of each other and of ppo-5 (80.9%). The goal's stop rule
triggers. Hard scores are flat too (77.7% → 76.5%). The ladder still
improves by about 3 points per step, so more self-play would likely buy
small head-to-head gains that the Medium and Hard yardsticks can no longer
measure.

**Final state:**
- `rl/runs/best.pt` = champion 7 (ppo-8-final): **76.5% ± 2.6 against
  Hard + table**, 81.4% ± 1.2 against Medium. The goal (≥ 55% against Hard
  over ≥ 1,000 duplicate deals) is met with a wide margin; it was first
  met by ppo-3 (61.1%).
- Ladder: `rl/runs/ladder.json`, champions 0–7.
- Play-time recipe: greedy policy with `RepetitionGuard` (and optionally
  endgame-table moves, which change results by less than the noise).
- **Later:** a stronger yardstick than Hard is needed for further
  progress (e.g. Hard with a longer search budget, or human games). Then
  M5 (desktop app) and M6 (learned setup).

## M5 (started on request): Neural opponent in the desktop app

- `rl/export.py` writes `rl/runs/best.palnet` (1,398,785 policy weights:
  512 wide, 3 layers per tower). `src/neural_bot.rs` runs it on the CPU,
  with the repetition guard, behind the same "deep" setup and endgame
  table as Medium and Hard (`HardBot::deal_neural`). A new menu button,
  "Neural", is enabled when the weights load (`PALACE_NEURAL` or the
  default path).
- **Parity check:** Rust NeuralBot vs Medium scores 79.5% ± 1.2 over
  4,000 games (`palace-rl-bench duel neural medium`), against 81.4% ± 1.2
  for the Python evaluation on other deals. That's a match.

## Ladder loop: champion 7 is the yardstick now

On request, training continues with the current champion as the yardstick
in place of Medium. `rl/ladder_loop.sh` trains from `rl/runs/champion.pt`,
keeping the last three champions in the past pool (`--pool-from`), and
gates each run. **New stop rule:** two runs in a row that fail the gate.

## M6: learned face-up row (setup), step 1: headroom

- **Design:** Hard's deep plan still does the stacking. Only the final
  choice of the face-up row (n of the seat's own pool cards, about 20–84
  distinct rank choices) is replaced. Code: `fixture_with` / `RowChoice`
  (deep's own path unchanged, and a test checks the deals are identical),
  `SetupMode` {Deep, Random, Net} for the env's home seat, and
  `rl/train_setup.py` (collect / fit / eval). The champion play network
  (ladder-007) plays **both** seats, so only the setup differs. Duplicate
  deals.
- **Sanity:** deep vs deep 50.1% ± 2.2 (2,009 games). **Random row vs
  deep 34.6% ± 1.5** (4,006 games): the row choice matters a lot.
- **Next:** 300k random-row games → fit the value of (pool, row) → argmax
  row vs deep over 4,000 fresh duplicate deals.
- **Round 1** (300k random-row games; 2×128 value net explains 13% of the
  outcome variance): **learned row vs deep 52.4% ± 1.5** (4,000 duplicate
  deals, W/L/D 1847/1657/496). That's a real but modest gain. Saved as
  `rl/runs/setup/setup-r1.*`.
- **Round 2** (running): 300k more games played near the network's own
  choice (`explore` mode: its row, or a random one half the time),
  refit on both parts, evaluated on fresh deals.
- **Round 2:** 600k games (random plus explore) → **53.6% ± 1.5 vs deep**
  (4,010 fresh duplicate deals, champion plays both seats). Saved as
  `setup-r2.*`.
- **Transfer check against Medium** (same 4,000 deals, champion 7 plays):
  deep setup 81.4% ± 1.2, learned setup 81.5% ± 1.2. **No gain against
  Medium.** The setup gain may be specific to the champion's own play as
  the opponent. The Hard check (idle machine, `rl/eval.py --setup`) will
  decide.

## ppo-9 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 9, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-9-final.pt vs ladder-007  53.3% ± 1.5%  W/L/D 1852/1588/560
rl/runs/ppo-9-final.pt vs ladder-006  54.3% ± 1.5%  W/L/D 1905/1558/537
rl/runs/ppo-9-final.pt vs ladder-005  57.5% ± 1.5%  W/L/D 2061/1462/477
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-9-final.pt: self-play 3002 games, truncated (draw) 0.0%, median plies 139, p95 253`
- **Decision:** **Promoted** to champion 8.

## Hard checks, 2026-12-18 (ladder paused, idle machine, same 1,000 deals as champion 7's 76.5%)

| Bot | vs Hard + table | W/L/D |
|---|---|---|
| champion 7, deep setup (earlier) | 76.5% ± 2.6 | 734/203/63 |
| champion 7, **learned setup r2** | 75.6% ± 2.7 | 733/220/47 |
| **champion 8** (ppo-9), deep setup | **77.5% ± 2.6** | 737/187/76 |

- **The learned setup does not transfer.** It beats deep by 3.6 points when
  the champion is the opponent, but gains nothing against Medium (81.5% vs
  81.4%) or Hard (75.6% vs 76.5%). It learned rows that suit play against
  the champion's own style, not rows that are better in general.
  **Decision:** keep deep in the app. Next try: collect setup data against a
  mix of opponents (champion, Medium, Easy) so only generally good rows pay.
- **best.pt = champion 8** (77.5% vs Hard), exported to
  `rl/runs/best.palnet` for the app.
- **Fix:** the trainer kept overwriting `best.pt` with its best-against-Medium
  checkpoint, and crashed on the champion-based `best.json`. Now the
  trainer writes `best-medium.pt`, and `gate.py` makes each new champion
  `best.pt`.

## M6 setup, round 3: data against a mix of opponents

- **Settings:** 450k random-row games, a third each against the champion,
  Medium and Easy (`rl/runs/setup-mixed/`).
- **Result:** vs deep with the champion as opponent **51.6% ± 1.5**
  (borderline); vs Medium **81.4% ± 1.2**, the same as deep (81.4%) on the
  same deals.
- **Conclusion and decision:** three tries, and no learned row beats Hard's
  deep row against Medium or Hard. The only gain (up to 53.6%) appears
  against the champion's own play, so it is opponent-specific. Within this
  approach (row choice from rank counts, stacking kept), deep is already
  about as good as it gets. **The app keeps the deep setup; M6 is shelved.**
  A future attempt would have to learn the stacking step too, or train the
  play network on varied setups at the same time.

## M6 reopened: setup is measured against the strongest player

- **User's point:** our play network is far stronger than Medium and Hard.
  Against them the play gap dominates, so a setup gain can't show. The
  right yardstick is the **strongest player in both seats, with only the
  setup model differing** (`rl/train_setup.py eval`, duplicate deals).
- **Transfer to a newer player:** setup round 2 with **champion 8**
  (never used for setup data) playing both seats: **53.5% ± 1.5 vs deep**
  (4,005 fresh deals). Same as with champion 7 (53.6%).
- **App:** the Neural opponent now picks its face-up row with the setup
  network (`rl/runs/best.palset`, or `PALACE_NEURAL_SETUP`); without the
  file it falls back to deep. Currently setup round 2.
- **Next:** round 4, explore data played by champion 8 around round 2's
  choices, then the same evaluation. A new setup model replaces the
  current one only if it beats it head-to-head (strongest player both
  seats) beyond the margin.

## ppo-10 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 10, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-10-final.pt vs ladder-008  52.5% ± 1.5%  W/L/D 1764/1567/669
rl/runs/ppo-10-final.pt vs ladder-007  54.7% ± 1.5%  W/L/D 1907/1534/559
rl/runs/ppo-10-final.pt vs ladder-006  57.1% ± 1.5%  W/L/D 1999/1432/569
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-10-final.pt: self-play 3004 games, truncated (draw) 0.0%, median plies 139, p95 260`
- **Decision:** **Promoted** to champion 9.
- **Setup round 4** (300k explore games played by champion 8; refit on all
  900k): **vs round 2 49.2% ± 1.5** (champion 8 in both seats, 4,004 fresh
  deals). No improvement; vs deep 53.0% ± 1.5. **Round 2 stays** as
  `rl/runs/best.palset`. More data of the same kind no longer helps, so the
  row choice from rank counts has plateaued at about +3.5 points over deep.
- Stacking and returning stay rule-based (deep), as decided with the user.
  Known-card leakage is priced in through game outcomes. An input for
  which hand cards are known to the opponent could be added if analysis
  shows a need.
- **Ladder:** ppo-10 → **champion 9** (52.5% ± 1.5 vs champion 8),
  `best.pt`; exported to `best.palnet` for the app.

## Overfitting guard: a fixed panel

- `rl/panel.py`: Medium on the **same** 4,000 deals every time, plus
  champions 0, 3 and 6 (4,000 deals each). Results go to
  `rl/runs/panel.jsonl`.

| Champion | vs Medium | vs ch. 0 | vs ch. 3 | vs ch. 6 |
|---|---|---|---|---|
| 6 | 81.7% | 78.0% | 60.8% | — |
| 7 | 80.3% | 77.0% | 60.6% | 54.6% |
| 8 | 79.9% | 76.9% | 62.6% | 55.6% |
| 9 | 80.3% | 78.1% | 62.8% | 56.7% |

- **Reading:** nothing drops beyond the margin, so there is **no
  overfitting yet**. But the gains concentrate on close relatives (+7
  against champion 6, +2 against champion 3, 0 against champion 0 and
  Medium). That's an early warning to watch.
- **Rule** (ladder loop, from its next restart): after each promotion,
  `panel.py --check` stops the loop if any column falls below the mean of
  earlier values by more than the 95% margin.

## ppo-11 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 11, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-11-final.pt vs ladder-009  51.8% ± 1.5%  W/L/D 1711/1568/721
rl/runs/ppo-11-final.pt vs ladder-008  53.2% ± 1.5%  W/L/D 1697/1441/862
rl/runs/ppo-11-final.pt vs ladder-007  55.3% ± 1.5%  W/L/D 1834/1411/755
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-11-final.pt: self-play 3000 games, truncated (draw) 0.0%, median plies 140, p95 266`
- **Decision:** **Promoted** to champion 10.

## ppo-12 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 12, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-12-final.pt vs ladder-010  51.0% ± 1.5%  W/L/D 1741/1657/602
rl/runs/ppo-12-final.pt vs ladder-009  52.1% ± 1.5%  W/L/D 1752/1580/668
rl/runs/ppo-12-final.pt vs ladder-008  55.2% ± 1.5%  W/L/D 1827/1413/760
not promoted (beats champion: False, holds against earlier: True)
```
- **Stall check:** `rl/runs/ppo-12-final.pt: self-play 3000 games, truncated (draw) 0.1%, median plies 156, p95 335`
- **Decision:** Not promoted (failed gates in a row: 1).

## ppo-13 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 13, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-13-final.pt vs ladder-010  52.5% ± 1.5%  W/L/D 1791/1591/618
rl/runs/ppo-13-final.pt vs ladder-009  52.6% ± 1.5%  W/L/D 1762/1552/686
rl/runs/ppo-13-final.pt vs ladder-008  56.4% ± 1.5%  W/L/D 1850/1335/815
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-13-final.pt: self-play 3000 games, truncated (draw) 0.0%, median plies 150, p95 306`
- **Decision:** **Promoted** to champion 11.

## Panel check: champions 10 and 11 (run by hand; the running loop predates the panel)

```
rl/runs/ladder-010.pt: medium 80.1% ±1.2%  ladder-000 76.4%  ladder-003 63.9%  ladder-006 58.1%
rl/runs/ladder-011.pt: medium 80.9% ±1.2%  ladder-000 78.1%  ladder-003 66.1%  ladder-006 59.2%
panel ok: no column dropped beyond the margin
```
- **Decision:** No sign of overfitting. Against older champions the score keeps rising (ch3: 62.8 → 66.1, ch6: 56.7 → 59.2), and against Medium it stays flat at about 80%. `best.palnet` was re-exported from champion 11 for the app.

## ppo-14 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 14, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-14-final.pt vs ladder-011  52.6% ± 1.5%  W/L/D 1913/1702/385
rl/runs/ppo-14-final.pt vs ladder-010  53.1% ± 1.5%  W/L/D 1940/1692/368
rl/runs/ppo-14-final.pt vs ladder-009  54.2% ± 1.5%  W/L/D 1963/1625/412
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-14-final.pt: self-play 3001 games, truncated (draw) 0.1%, median plies 168, p95 333`
- **Decision:** **Promoted** to champion 12.

## ppo-15 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 15, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-15-final.pt vs ladder-012  51.9% ± 1.5%  W/L/D 1913/1762/325
rl/runs/ppo-15-final.pt vs ladder-011  54.6% ± 1.5%  W/L/D 1972/1602/426
rl/runs/ppo-15-final.pt vs ladder-010  54.4% ± 1.5%  W/L/D 1982/1626/392
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-15-final.pt: self-play 3001 games, truncated (draw) 0.0%, median plies 166, p95 332`
- **Decision:** **Promoted** to champion 13.

## Panel check: champions 12 and 13 (run by hand)

```
rl/runs/ladder-012.pt: medium 81.6% ±1.2%  ladder-000 76.6%  ladder-003 65.5%  ladder-006 58.0%
rl/runs/ladder-013.pt: medium 81.8% ±1.2%  ladder-000 77.7%  ladder-003 66.2%  ladder-006 60.5%
panel ok: no column dropped beyond the margin
```
- **Decision:** No overfitting. Against Medium the score holds at about 81–82%; against the older champions it keeps rising (ch6: 59.2 → 60.5). `best.palnet` was re-exported from champion 13.

## ppo-16 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 16, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-16-final.pt vs ladder-013  52.0% ± 1.5%  W/L/D 1914/1753/333
rl/runs/ppo-16-final.pt vs ladder-012  52.9% ± 1.5%  W/L/D 1965/1734/301
rl/runs/ppo-16-final.pt vs ladder-011  55.2% ± 1.5%  W/L/D 2012/1592/396
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-16-final.pt: self-play 3000 games, truncated (draw) 0.0%, median plies 152, p95 294`
- **Decision:** **Promoted** to champion 14.

## Hard check and panel: champion 14 (ppo-16)

Training paused (loop stopped 4 min into ppo-17), idle machine, 8 parallel, 1,000 deals:

```
rl/runs/ladder-014.pt: vs hard-table  79.0% ± 2.5%  W/L/D 762/183/55  (600s, 8 parallel)
rl/runs/ladder-014.pt: medium 81.5% ±1.2%  ladder-000 78.3%  ladder-003 67.1%  ladder-006 60.1%
panel ok: no column dropped beyond the margin
```
- **Decision:** best Hard result so far (champion 8: 77.5%), within the margin of
  error. Champion 14 is the release candidate for the app. `best.palnet` exported.
  Ladder restarted at ppo-18 with the loop script that runs the panel itself.

## ppo-18 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 18, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-18-final.pt vs ladder-014  51.8% ± 1.5%  W/L/D 1925/1784/291
rl/runs/ppo-18-final.pt vs ladder-013  52.7% ± 1.5%  W/L/D 1940/1723/337
rl/runs/ppo-18-final.pt vs ladder-012  53.4% ± 1.5%  W/L/D 1995/1719/286
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-18-final.pt: self-play 3003 games, truncated (draw) 0.1%, median plies 160, p95 310`
- **Fixed panel** (Medium on fixed deals, champions 0/3/6):
```
rl/runs/ppo-18-final.pt: medium 81.9% ±1.2%  ladder-000 79.6%  ladder-003 66.3%  ladder-006 60.1%
panel ok: no column dropped beyond the margin
```
- **Decision:** **Promoted** to champion 15.

## ppo-19 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 19, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-19-final.pt vs ladder-015  52.0% ± 1.5%  W/L/D 1927/1768/305
rl/runs/ppo-19-final.pt vs ladder-014  49.8% ± 1.5%  W/L/D 1849/1865/286
rl/runs/ppo-19-final.pt vs ladder-013  52.3% ± 1.5%  W/L/D 1924/1741/335
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-19-final.pt: self-play 3003 games, truncated (draw) 0.0%, median plies 155, p95 298`
- **Fixed panel** (Medium on fixed deals, champions 0/3/6):
```
rl/runs/ppo-19-final.pt: medium 82.2% ±1.2%  ladder-000 79.1%  ladder-003 66.2%  ladder-006 61.5%
panel ok: no column dropped beyond the margin
```
- **Decision:** **Promoted** to champion 16.

## ppo-20 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 20, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-20-final.pt vs ladder-016  51.3% ± 1.5%  W/L/D 1889/1786/325
rl/runs/ppo-20-final.pt vs ladder-015  52.0% ± 1.5%  W/L/D 1934/1770/296
rl/runs/ppo-20-final.pt vs ladder-014  52.0% ± 1.5%  W/L/D 1920/1757/323
not promoted (beats champion: False, holds against earlier: True)
```
- **Stall check:** `rl/runs/ppo-20-final.pt: self-play 3002 games, truncated (draw) 0.1%, median plies 165, p95 323`
- **Decision:** Not promoted (failed gates in a row: 1).

## ppo-21 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 21, plus the last three champions kept in the past pool.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-21-final.pt vs ladder-016  50.7% ± 1.5%  W/L/D 1868/1813/319
rl/runs/ppo-21-final.pt vs ladder-015  51.4% ± 1.5%  W/L/D 1916/1804/280
rl/runs/ppo-21-final.pt vs ladder-014  51.3% ± 1.5%  W/L/D 1898/1794/308
not promoted (beats champion: False, holds against earlier: True)
```
- **Stall check:** `rl/runs/ppo-21-final.pt: self-play 3004 games, truncated (draw) 0.0%, median plies 166, p95 319`
- **Decision:** Not promoted (failed gates in a row: 2).

## Ladder loop stopped: two failed gates in a row, or a panel regression

## Ladder stalled at champion 16; release network

The loop stopped after ppo-20 and ppo-21 both failed the gate (51.3% and
50.7% against champion 16, inside the margin). Champion 16 checked against
Hard on an idle machine (8 parallel, 1,000 deals):

```
rl/runs/ladder-016.pt: vs hard-table  81.2% ± 2.4%  W/L/D 779/156/65  (637s, 8 parallel)
```

Shipped in the app as `assets/neural/palace.palnet` (f16, `rl/export.py --half`).
Rust duel against Medium on the same deals:

| Network | Cards per row | vs Medium | W/L/D |
|---|---|---|---|
| champion 16, f16 | 3 | 83.3% ± 1.2 | 3235/575/190 |
| champion 16, f32 | 3 | 83.2% ± 1.2 | 3231/578/191 |
| champion 16, f16 | 4 | 75.0% ± 1.9 | 1433/434/133 |
| champion 14, f16 | 3 | 81.6% ± 1.2 | 3168/641/191 |
| champion 14, f32 | 3 | 81.7% ± 1.2 | 3171/638/191 |
| champion 14, f16 | 4 | 72.8% ± 2.0 | 1377/467/156 |

- **Decision:** ship champion 16. It is the best against Hard (81.2%, champion
  14: 79.0%), beat 14 directly in the ladder, and passed the panel. f16 plays
  the same as f32.

## Mixed 3/4 cards per row (from champion 16)

Champion 16 was trained on 3 cards per row only: 83% against Medium there,
75% with 4. The user's playtest agreed (good at 3, weaker at 4).

- **Change:** `train_ppo.py --four-frac F` splits every environment group
  (self-play, past pool, Medium, Easy) between 3 and 4 cards per row and
  also reports 4-per-row Medium in evaluations. `gate.py --four-frac F`
  plays that share of the gate deals with 4 per row. `panel.py` gains a
  fixed Medium-at-4-per-row column, so a loss at 3 per row still shows up.
  The same network keeps learning: its inputs already carry the deal size.
- **Panel baseline:**
  `rl/runs/ladder-016.pt: medium 82.2% ±1.2%  medium-4row 75.8%  ladder-000 78.9%  ladder-003 66.3%  ladder-006 61.0%`
- **Fix:** the trainer's best-medium record no longer accepts a score from
  fewer games than the one it replaces. A 2-update smoke run had replaced it
  with a 200-game score, so it was restored to ppo-21 update 390 (84.0%).
- **Plan:** ladder loop from ppo-22 with `FOUR=0.5 WARMUP=10` (critic
  warm-up for the new 4-per-row positions). It stops after 2 failed gates or
  a panel regression.

## ppo-22 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 22, plus the last three champions kept in the past pool; 4 cards per row in a 0.5 share of games and gate deals; critic warm-up 10.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-22-final.pt vs ladder-016  54.6% ± 1.5%  W/L/D 2019/1650/331
rl/runs/ppo-22-final.pt vs ladder-015  55.3% ± 1.5%  W/L/D 2094/1667/239
rl/runs/ppo-22-final.pt vs ladder-014  56.2% ± 1.5%  W/L/D 2102/1602/296
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-22-final.pt: self-play 3000 games, truncated (draw) 0.0%, median plies 150, p95 283`
- **Fixed panel** (Medium on fixed deals at 3 and 4 per row, champions 0/3/6):
```
rl/runs/ppo-22-final.pt: medium 82.1% ±1.2%  medium-4row 80.2%  ladder-000 79.3%  ladder-003 68.3%  ladder-006 59.7%
panel ok: no column dropped beyond the margin
```
- **Decision:** **Promoted** to champion 17.

## ppo-23 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 23, plus the last three champions kept in the past pool; 4 cards per row in a 0.5 share of games and gate deals; critic warm-up 10.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-23-final.pt vs ladder-017  52.2% ± 1.5%  W/L/D 1927/1748/325
rl/runs/ppo-23-final.pt vs ladder-016  55.7% ± 1.5%  W/L/D 2092/1637/271
rl/runs/ppo-23-final.pt vs ladder-015  56.9% ± 1.5%  W/L/D 2148/1595/257
PROMOTED: new champion
```
- **Stall check:** `rl/runs/ppo-23-final.pt: self-play 3000 games, truncated (draw) 0.0%, median plies 160, p95 296`
- **Fixed panel** (Medium on fixed deals at 3 and 4 per row, champions 0/3/6):
```
rl/runs/ppo-23-final.pt: medium 83.9% ±1.1%  medium-4row 81.7%  ladder-000 79.5%  ladder-003 70.2%  ladder-006 62.0%
panel ok: no column dropped beyond the margin
```
- **Decision:** **Promoted** to champion 18.

## ppo-24 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 24, plus the last three champions kept in the past pool; 4 cards per row in a 0.5 share of games and gate deals; critic warm-up 10.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-24-final.pt vs ladder-018  49.8% ± 1.5%  W/L/D 1824/1842/334
rl/runs/ppo-24-final.pt vs ladder-017  52.1% ± 1.5%  W/L/D 1913/1745/342
rl/runs/ppo-24-final.pt vs ladder-016  56.2% ± 1.5%  W/L/D 2105/1610/285
not promoted (beats champion: False, holds against earlier: True)
```
- **Stall check:** `rl/runs/ppo-24-final.pt: self-play 3000 games, truncated (draw) 0.1%, median plies 167, p95 328`
- **Decision:** Not promoted (failed gates in a row: 1).

## ppo-25 (ladder loop): from the current champion

- **Settings:** as ppo-8, seed 25, plus the last three champions kept in the past pool; 4 cards per row in a 0.5 share of games and gate deals; critic warm-up 10.
- **Gate** (4,000 fresh deals per opponent, guard on):
```
rl/runs/ppo-25-final.pt vs ladder-018  51.0% ± 1.5%  W/L/D 1895/1818/287
rl/runs/ppo-25-final.pt vs ladder-017  52.6% ± 1.5%  W/L/D 1960/1750/290
rl/runs/ppo-25-final.pt vs ladder-016  56.6% ± 1.5%  W/L/D 2129/1602/269
not promoted (beats champion: False, holds against earlier: True)
```
- **Stall check:** `rl/runs/ppo-25-final.pt: self-play 3006 games, truncated (draw) 0.1%, median plies 157, p95 299`
- **Decision:** Not promoted (failed gates in a row: 2).

## Ladder loop stopped: two failed gates in a row, or a panel regression

## Hard check: champion 18 (after the mixed 3/4-per-row ladder)

Idle machine, 8 parallel games, `hard-table`, 500 duplicate deals (1,000 games) per size,
f16 export of `rl/runs/ladder-018.pt`:
```
3 per row: neural score 0.798 ±0.025  W/L/D 766/169/65
4 per row: neural score 0.779 ±0.026  W/L/D 748/189/63
```
- Against Hard at 3 per row it matches champion 16 (81.2% ± 2.4), so the mixed
  training cost nothing there. Against Medium at 4 per row it gained about 6
  points (panel 81.7% vs 75.8%).
- **Pickup habit** (new counter in `palace-rl-bench duel`): the policy takes the
  pile voluntarily about 9 times per game while the stock lasts (about 26 cards),
  where Medium and Hard never do. Hard is then forced to take about 40 cards
  per game. It is a learned strategy, not a rule change; whether the bot depends
  on it is untested.
  Recounted after a review: a pickup now counts as voluntary whenever another
  action was legal, a gamble included. The picture holds: against Medium at
  3 per row the bot picks up voluntarily 9.0 times per game while the stock
  lasts and Medium 0.0 times; against Hard (400 games) 9.3 and 0.0. With the
  stock empty Hard picks up voluntarily 0.8 times per game, Medium about 0.
- **Decision:** champion 18 is the candidate to replace champion 16 in
  `assets/neural/palace.palnet`.

## Standard baseline

The embedded House champion 18 scored 67.55% ± 1.22 percentage points
against Easy under Standard rules on 2,000 paired deals starting at
seed 2^55 (2,683 wins, 1,279 losses, 38 draws, all 38 at the ply limit).
Both games used desktop setup with Auto draw. The Rust benchmark uses the
built-in half-precision policy, with no endgame table. These seeds are
separate from training, promotion and final qualification.

## Standard PPO round1

- Against house from seed 72057594037937936, 68.36% ± 1.15% (2620 wins, 1151 losses, 229 draws, 229 truncated).

Promoted.

## Standard PPO round2

- Against rl/runs/standard/round1/policy.palnet from seed 72057594037947936, 54.11% ± 1.07% (1823 wins, 1494 losses, 683 draws, 683 truncated).
- Against house from seed 72057594037947936, 67.89% ± 1.16% (2584 wins, 1153 losses, 263 draws, 263 truncated).

Promoted.

## Standard PPO round3

- Against rl/runs/standard/round2/policy.palnet from seed 72057594037957936, 51.88% ± 1.06% (1782 wins, 1632 losses, 586 draws, 586 truncated).
- Against rl/runs/standard/round1/policy.palnet from seed 72057594037957936, 56.21% ± 1.06% (1919 wins, 1422 losses, 659 draws, 659 truncated).
- Against house from seed 72057594037957936, 69.01% ± 1.15% (2614 wins, 1093 losses, 293 draws, 293 truncated).

Promoted.

## Standard PPO round4

- Against rl/runs/standard/round3/policy.palnet from seed 72057594037967936, 52.89% ± 1.04% (1813 wins, 1582 losses, 605 draws, 605 truncated).
- Against rl/runs/standard/round2/policy.palnet from seed 72057594037967936, 53.67% ± 1.06% (1811 wins, 1517 losses, 672 draws, 672 truncated).
- Against rl/runs/standard/round1/policy.palnet from seed 72057594037967936, 57.43% ± 1.07% (1913 wins, 1319 losses, 768 draws, 768 truncated).

Promoted.

## Standard PPO round5

- Against rl/runs/standard/round4/policy.palnet from seed 72057594037977936, 51.28% ± 1.07% (1691 wins, 1589 losses, 720 draws, 720 truncated).
- Against rl/runs/standard/round3/policy.palnet from seed 72057594037977936, 52.92% ± 1.05% (1797 wins, 1563 losses, 640 draws, 640 truncated).
- Against rl/runs/standard/round2/policy.palnet from seed 72057594037977936, 55.02% ± 1.04% (1856 wins, 1454 losses, 690 draws, 690 truncated).

Promoted.

## Standard PPO round6

- Against rl/runs/standard/round5/policy.palnet from seed 72057594037987936, 51.86% ± 1.07% (1715 wins, 1566 losses, 719 draws, 719 truncated).
- Against rl/runs/standard/round4/policy.palnet from seed 72057594037987936, 53.46% ± 1.08% (1783 wins, 1506 losses, 711 draws, 711 truncated).
- Against rl/runs/standard/round3/policy.palnet from seed 72057594037987936, 53.59% ± 1.06% (1803 wins, 1516 losses, 681 draws, 681 truncated).

Promoted.

## Standard PPO round7

- Against rl/runs/standard/round6/policy.palnet from seed 72057594037997936, 51.61% ± 1.03% (1657 wins, 1528 losses, 815 draws, 815 truncated).
- Against rl/runs/standard/round5/policy.palnet from seed 72057594037997936, 52.14% ± 1.01% (1659 wins, 1488 losses, 853 draws, 853 truncated).
- Against rl/runs/standard/round4/policy.palnet from seed 72057594037997936, 53.30% ± 1.07% (1740 wins, 1476 losses, 784 draws, 784 truncated).

Promoted.

## Standard PPO round8

- Against rl/runs/standard/round7/policy.palnet from seed 72057594038007936, 51.94% ± 1.05% (1640 wins, 1485 losses, 875 draws, 875 truncated).
- Against rl/runs/standard/round6/policy.palnet from seed 72057594038007936, 52.61% ± 1.07% (1691 wins, 1482 losses, 827 draws, 827 truncated).
- Against rl/runs/standard/round5/policy.palnet from seed 72057594038007936, 52.56% ± 1.05% (1646 wins, 1441 losses, 913 draws, 913 truncated).

Promoted.

## Standard PPO round9

- Against rl/runs/standard/round8/policy.palnet from seed 72057594038017936, 50.56% ± 1.07% (1618 wins, 1573 losses, 809 draws, 809 truncated).
- Against rl/runs/standard/round7/policy.palnet from seed 72057594038017936, 52.08% ± 1.08% (1677 wins, 1511 losses, 812 draws, 812 truncated).
- Against rl/runs/standard/round6/policy.palnet from seed 72057594038017936, 51.75% ± 1.11% (1700 wins, 1560 losses, 740 draws, 740 truncated).

Not promoted.

## Standard PPO round10

- Against rl/runs/standard/round8/policy.palnet from seed 72057594038027936, 51.08% ± 1.09% (1668 wins, 1582 losses, 750 draws, 750 truncated).
- Against rl/runs/standard/round7/policy.palnet from seed 72057594038027936, 51.64% ± 1.08% (1663 wins, 1532 losses, 805 draws, 805 truncated).
- Against rl/runs/standard/round6/policy.palnet from seed 72057594038027936, 52.12% ± 1.05% (1678 wins, 1508 losses, 814 draws, 814 truncated).

Not promoted.

## Standard PPO final

- Against easy from seed 288230376151711744, 82.14% ± 0.66% (7987 wins, 1558 losses, 455 draws, 455 truncated).
- Against house from seed 288230376151711744, 69.99% ± 0.70% (6314 wins, 2316 losses, 1370 draws, 1370 truncated).

Qualified rl/runs/standard/round8/policy.palnet.

## Standard PPO threefold round1

- Against rl/runs/standard/threefold/base.palnet from seed 144115188075865872, 55.04% ± 0.97% (1407 wins, 1004 losses, 1589 draws, 1477 by repetition, 112 truncated). Candidate table moves 54.

Promoted.

## Standard PPO threefold round2

- Against rl/runs/standard/threefold/round1/policy.palnet from seed 144115188075875872, 51.16% ± 0.94% (1131 wins, 1038 losses, 1831 draws, 1738 by repetition, 93 truncated). Candidate table moves 44.
- Against rl/runs/standard/threefold/base.palnet from seed 144115188075875872, 56.61% ± 0.94% (1390 wins, 861 losses, 1749 draws, 1637 by repetition, 112 truncated). Candidate table moves 51.

Promoted.

## Standard PPO threefold round3

- Against rl/runs/standard/threefold/round2/policy.palnet from seed 144115188075885872, 50.85% ± 0.92% (998 wins, 930 losses, 2072 draws, 1895 by repetition, 177 truncated). Candidate table moves 40.
- Against rl/runs/standard/threefold/round1/policy.palnet from seed 144115188075885872, 52.84% ± 0.93% (1163 wins, 936 losses, 1901 draws, 1759 by repetition, 142 truncated). Candidate table moves 48.
- Against rl/runs/standard/threefold/base.palnet from seed 144115188075885872, 56.95% ± 0.94% (1371 wins, 815 losses, 1814 draws, 1656 by repetition, 158 truncated). Candidate table moves 41.

Not promoted.

## Standard PPO threefold round4

- Against rl/runs/standard/threefold/round2/policy.palnet from seed 144115188075895872, 51.52% ± 0.92% (1047 wins, 925 losses, 2028 draws, 1908 by repetition, 120 truncated). Candidate table moves 33.
- Against rl/runs/standard/threefold/round1/policy.palnet from seed 144115188075895872, 52.86% ± 0.93% (1161 wins, 932 losses, 1907 draws, 1815 by repetition, 92 truncated). Candidate table moves 41.
- Against rl/runs/standard/threefold/base.palnet from seed 144115188075895872, 56.43% ± 0.96% (1364 wins, 850 losses, 1786 draws, 1673 by repetition, 113 truncated). Candidate table moves 45.

Promoted.

## Standard PPO threefold round5

- Against rl/runs/standard/threefold/round4/policy.palnet from seed 144115188075905872, 49.81% ± 0.90% (944 wins, 959 losses, 2097 draws, 1992 by repetition, 105 truncated). Candidate table moves 49.
- Against rl/runs/standard/threefold/round2/policy.palnet from seed 144115188075905872, 52.16% ± 0.93% (1042 wins, 869 losses, 2089 draws, 1976 by repetition, 113 truncated). Candidate table moves 47.
- Against rl/runs/standard/threefold/round1/policy.palnet from seed 144115188075905872, 53.27% ± 0.91% (1152 wins, 890 losses, 1958 draws, 1881 by repetition, 77 truncated). Candidate table moves 55.

Not promoted.

## Standard PPO threefold round6

- Against rl/runs/standard/threefold/round4/policy.palnet from seed 144115188075915872, 51.11% ± 0.90% (967 wins, 878 losses, 2155 draws, 2052 by repetition, 103 truncated). Candidate table moves 34.
- Against rl/runs/standard/threefold/round2/policy.palnet from seed 144115188075915872, 52.00% ± 0.89% (1015 wins, 855 losses, 2130 draws, 2022 by repetition, 108 truncated). Candidate table moves 41.
- Against rl/runs/standard/threefold/round1/policy.palnet from seed 144115188075915872, 53.65% ± 0.94% (1153 wins, 861 losses, 1986 draws, 1879 by repetition, 107 truncated). Candidate table moves 49.

Promoted.

## Standard PPO threefold round7

- Against rl/runs/standard/threefold/round6/policy.palnet from seed 144115188075925872, 50.92% ± 0.87% (906 wins, 832 losses, 2262 draws, 2162 by repetition, 100 truncated). Candidate table moves 35.
- Against rl/runs/standard/threefold/round4/policy.palnet from seed 144115188075925872, 51.39% ± 0.90% (981 wins, 870 losses, 2149 draws, 2039 by repetition, 110 truncated). Candidate table moves 43.
- Against rl/runs/standard/threefold/round2/policy.palnet from seed 144115188075925872, 52.18% ± 0.90% (1011 wins, 837 losses, 2152 draws, 2034 by repetition, 118 truncated). Candidate table moves 32.

Promoted.

## Standard PPO threefold round8

- Against rl/runs/standard/threefold/round7/policy.palnet from seed 144115188075935872, 51.09% ± 0.89% (941 wins, 854 losses, 2205 draws, 2093 by repetition, 112 truncated). Candidate table moves 28.
- Against rl/runs/standard/threefold/round6/policy.palnet from seed 144115188075935872, 51.39% ± 0.91% (989 wins, 878 losses, 2133 draws, 2033 by repetition, 100 truncated). Candidate table moves 42.
- Against rl/runs/standard/threefold/round4/policy.palnet from seed 144115188075935872, 52.49% ± 0.95% (1066 wins, 867 losses, 2067 draws, 1955 by repetition, 112 truncated). Candidate table moves 47.

Promoted.

## Standard PPO threefold round9

- Against rl/runs/standard/threefold/round8/policy.palnet from seed 144115188075945872, 51.21% ± 0.91% (979 wins, 882 losses, 2139 draws, 2069 by repetition, 70 truncated). Candidate table moves 37.
- Against rl/runs/standard/threefold/round7/policy.palnet from seed 144115188075945872, 50.01% ± 0.85% (894 wins, 893 losses, 2213 draws, 2136 by repetition, 77 truncated). Candidate table moves 34.
- Against rl/runs/standard/threefold/round6/policy.palnet from seed 144115188075945872, 51.62% ± 0.88% (994 wins, 864 losses, 2142 draws, 2050 by repetition, 92 truncated). Candidate table moves 37.

Promoted.

## Standard PPO threefold round10

- Against rl/runs/standard/threefold/round9/policy.palnet from seed 144115188075955872, 50.72% ± 0.87% (909 wins, 851 losses, 2240 draws, 2152 by repetition, 88 truncated). Candidate table moves 30.
- Against rl/runs/standard/threefold/round8/policy.palnet from seed 144115188075955872, 50.76% ± 0.89% (942 wins, 881 losses, 2177 draws, 2087 by repetition, 90 truncated). Candidate table moves 38.
- Against rl/runs/standard/threefold/round7/policy.palnet from seed 144115188075955872, 51.31% ± 0.87% (888 wins, 783 losses, 2329 draws, 2219 by repetition, 110 truncated). Candidate table moves 14.

Not promoted.

## Standard PPO threefold final

- Against easy from seed 576460752303423488, 81.19% ± 0.55% (7075 wins, 836 losses, 2089 draws, 2089 by repetition, 0 truncated). Candidate table moves 158.
- Against house from seed 576460752303423488, 72.01% ± 0.57% (5606 wins, 1204 losses, 3190 draws, 3157 by repetition, 33 truncated). Candidate table moves 111.

Qualified rl/runs/standard/threefold/round9/policy.palnet.

## Threefold controls and direct comparison

Replaying the original 5,000 paired deals per opponent with the original
Standard round 8 policy and threefold repetition, without table moves,
yielded 81.71% ± 0.65 percentage points against Easy (7810/1468/722,
all draws by repetition) and 68.99% ± 0.67 against the House policy
(5862/2064/2074, 1769 by repetition and 305 truncated). The combined
truncation count fell from 1825 to 305.

The new ladder used the v2 Standard table. Its packed bytes match v1.
During training the learner played 95,521 table moves across ten runs.
The final comparison used the table for each neural seat. Easy used its
usual policy. Against Easy, 7075 wins and 2089 draws give 81.195%.

On an independent 2,000 paired deals starting at seed 2^60, threefold
round 9 scored 58.59% ± 0.92 percentage points against original Standard
round 8 with both using the same Standard table. There were 1409 wins,
722 losses and 1869 draws (1784 repetitions and 85 truncations).
The candidate used 38 table moves. The high draw rate limits how far
results against similar neural policies generalize to human opponents.
