# Neural opponent weights

`palace.palnet` is the policy network behind the **Neural** difficulty. The app
embeds it with `include_bytes!` (see `src/neural_bot.rs`), so packaged builds
need no extra files.

- **Checkpoint:** ladder champion 16 (`rl/runs/ladder-016.pt`, from run ppo-19),
  the last champion before the ladder stalled (two later runs failed the gate).
- **Format:** `PALNET2`: the `PALNET1` layout with f16 tensors, written by
  `python rl/export.py --half`. It is 2.8 MB, half the size of the f32 export.
  On the same 4,000 games against Medium it scored 83.3% and the f32 export
  83.2%; only 3 or 4 of those games ended differently.
- **Strength:** 81.2% ± 2.4% against Hard with the endgame table (1,000
  duplicate deals) and 83.3% against Medium. With 4 cards per row, which it
  was not trained on, 75.0% against Medium. The setup is Hard's deep plan.
  `RL_LOG.md` has every run and check.

The network's inputs are tied to the encoders in `src/rl.rs` (`OBS_DIM`,
`ACT_DIM`). If those change, export and commit a new file with the same code.
To try another checkpoint without rebuilding, set `PALACE_NEURAL` to a
`.palnet` file.

To update:

```sh
nix develop .#rl -c python rl/export.py --half rl/runs/ladder-NNN.pt assets/neural/palace.palnet
```
