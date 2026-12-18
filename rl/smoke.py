"""M1 smoke test: run the Rust environment from Python with (a) uniform
random choices and (b) an untrained PyTorch action-scoring network, and
report throughput. Usage (from the repo root):

    nix develop .#rl -c rl/build.sh
    nix develop .#rl -c python rl/smoke.py
"""
import time

import numpy as np
import torch
from torch import nn

import palace_rl
from palace_rl import ACT_DIM, OBS_DIM, VecEnv


class ActionScorer(nn.Module):
    """Encode the state once, score every legal action against it."""

    def __init__(self, hidden: int = 256):
        super().__init__()
        self.state = nn.Sequential(nn.Linear(OBS_DIM, hidden), nn.ReLU(),
                                   nn.Linear(hidden, hidden), nn.ReLU())
        self.action = nn.Sequential(nn.Linear(ACT_DIM, hidden), nn.ReLU(),
                                    nn.Linear(hidden, hidden))
        self.value = nn.Linear(hidden, 1)

    def forward(self, obs, actions, owner):
        s = self.state(obs)                           # (n, h)
        logits = (self.action(actions) * s[owner]).sum(-1)  # (total,)
        return logits, self.value(s).squeeze(-1)


def segment_sample(logits: torch.Tensor, offsets: np.ndarray) -> np.ndarray:
    """Sample one index per CSR segment (softmax within each env's menu)."""
    n = len(offsets) - 1
    counts = torch.as_tensor(np.diff(offsets))
    width = int(counts.max())
    padded = torch.full((n, width), float("-inf"))
    owner = torch.repeat_interleave(torch.arange(n), counts)
    col = torch.arange(len(logits)) - torch.as_tensor(offsets[:-1]).repeat_interleave(counts)
    padded[owner, col] = logits
    return torch.distributions.Categorical(logits=padded).sample().numpy()


def run(label, env, choose, seconds=5.0):
    games = decisions = draws = truncated = 0
    t0 = time.perf_counter()
    while time.perf_counter() - t0 < seconds:
        batch = env.observe()
        res = env.step(choose(batch))
        decisions += env.n
        games += int(res.done.sum())
        draws += int((res.done & (res.winner < 0)).sum())
        truncated += int(res.truncated.sum())
    dt = time.perf_counter() - t0
    print(f"{label:<28} {decisions / dt:>9.0f} decisions/s {games / dt:>7.0f} games/s "
          f"(draws {draws}, truncated {truncated} of {games})")


def main():
    torch.set_num_threads(8)
    print(f"palace_rl: obs {OBS_DIM}, action {ACT_DIM}, privileged {palace_rl.PRIV_DIM}")
    rng = np.random.default_rng(0)

    def random_choice(b):
        return (rng.random(env.n) * b.counts).astype(np.int64)

    env = VecEnv(1024, "self", seed=1)
    run("random self-play", env, random_choice)
    env = VecEnv(1024, "easy", seed=2)
    run("random vs easy", env, random_choice)

    model = ActionScorer()
    model.eval()

    def net_choice(b):
        with torch.no_grad():
            owner = torch.repeat_interleave(torch.arange(env.n), torch.as_tensor(b.counts))
            logits, _ = model(torch.from_numpy(b.obs), torch.from_numpy(b.actions), owner)
        return segment_sample(logits, b.offsets)

    env = VecEnv(1024, "self", seed=3)
    run("untrained net self-play", env, net_choice)
    env = VecEnv(1024, "easy", seed=4)
    run("untrained net vs easy", env, net_choice)


if __name__ == "__main__":
    main()
