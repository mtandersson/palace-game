"""Self-play stall check: share of games each checkpoint cuts at the ply limit.

Usage: python rl/stalls.py [--no-guard] CHECKPOINT [CHECKPOINT ...]"""
import numpy as np, sys
from palace_rl import VecEnv
from palace_rl.model import load, act, RepetitionGuard
guard = "--no-guard" not in sys.argv
for path in [a for a in sys.argv[1:] if not a.startswith("--")]:
    m = load(path)
    env = VecEnv(512, "self", seed=99)
    games = trunc = 0; lengths = []
    plies = np.zeros(env.n, int); rep = RepetitionGuard(env.n)
    while games < 3000:
        b = env.observe()
        again = rep.check(b.obs, b.seats) if guard else None
        pick, _, _ = act(m, b.obs, b.actions, b.offsets, "cpu", greedy=True, sample=again)
        r = env.step(pick); plies += 1; rep.reset(r.done)
        d = np.asarray(r.done, bool)
        games += d.sum(); trunc += np.asarray(r.truncated, bool)[d].sum()
        lengths += list(plies[d]); plies[d] = 0
    print(f"{path}{'' if guard else ' (no guard)'}: self-play {games} games, truncated (draw) {trunc/games:.1%}, median plies {np.median(lengths):.0f}, p95 {np.percentile(lengths,95):.0f}")
