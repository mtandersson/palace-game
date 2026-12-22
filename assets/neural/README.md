# Neural opponent weights

`palace.palnet` is the policy network behind the **Neural** difficulty. The app
embeds it with `include_bytes!` (see `src/neural_bot.rs`), so packaged builds
need no extra files.

- **Checkpoint:** ladder champion 18 (`rl/runs/ladder-018.pt`, from run ppo-23),
  trained on a mix of 3 and 4 cards per row. It is the last champion before
  the ladder stalled (two later runs failed the gate).
- **Format:** `PALNET2`: the `PALNET1` layout with f16 tensors, written by
  `python rl/export.py --half`. It is 2.8 MB, half the size of the f32 export.
  For champion 16, on the same 4,000 games against Medium, the f16 export
  scored 83.3% and the f32 export 83.2%.
- **Strength:** against Hard with the endgame table (1,000 games each),
  79.8% ± 2.5% with 3 cards per row and 77.9% ± 2.6% with 4. On the fixed
  Medium panel, 83.9% with 3 and 81.7% with 4 (champion 16: 82.2% and
  75.8%). The setup is Hard's deep plan.
  `RL_LOG.md` has every run and check.

The network's inputs are tied to the encoders in `src/rl.rs` (`OBS_DIM`,
`ACT_DIM`). If those change, export and commit a new file with the same code.
To try another checkpoint without rebuilding, set `PALACE_NEURAL` to a
`.palnet` file.

To update:

```sh
nix develop .#rl -c python rl/export.py --half rl/runs/ladder-NNN.pt assets/neural/palace.palnet
```

The separate Standard policy is embedded when standard.palnet is present
at build time. For local testing, PALACE_NEURAL_STANDARD overrides only
that policy. Standard never falls back to House weights or the House table.
See the Standard section of RL_PLAN.md for training and qualification.

The shipped Standard model is the half-precision export of round 9 from
the threefold repetition ladder. It starts from the original Standard
round 8 policy. The final candidate used the Standard table in training
and evaluation. Both neural seats have access to the same table.
Over paired Standard deals, it scored 81.2% against Easy, 72.01% against
the House policy and 58.59% against its predecessor. A draw counts half.
See RL_LOG.md for repetition draws, truncations and confidence intervals.
