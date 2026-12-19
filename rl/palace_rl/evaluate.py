"""Duplicate-deal evaluation of a network against a built-in opponent."""
import math
from dataclasses import dataclass

import numpy as np
import torch

from . import VecEnv
from .model import PalaceNet, RepetitionGuard, Segments, masked_log_softmax

# Training never uses seeds this high, so evaluation deals are unseen.
EVAL_SEED = 1 << 40


@dataclass
class EvalResult:
    opponent: str
    games: int
    wins: int
    losses: int
    draws: int

    @property
    def score(self) -> float:
        return (self.wins + 0.5 * self.draws) / max(self.games, 1)

    @property
    def ci95(self) -> float:
        p = self.score
        return 1.96 * math.sqrt(max(p * (1 - p), 1e-9) / max(self.games, 1))

    def __str__(self) -> str:
        return (f"vs {self.opponent:<7} {self.score:6.1%} ±{self.ci95:5.1%}  "
                f"W/L/D {self.wins}/{self.losses}/{self.draws}")


@torch.no_grad()
def evaluate(model: PalaceNet, opponent: str, games: int = 2000, device="cpu",
             envs: int = 512, greedy: bool = True, seed: int = EVAL_SEED,
             tablebase: bool = False, guard: bool = True, setup: str = None,
             cards_per_row: int = 3) -> EvalResult:
    """Each deal is played twice with seats swapped; counts the first
    ``games`` finished games. With ``tablebase`` the network plays the
    endgame table's move wherever the table covers the position."""
    model.eval()
    env = VecEnv(min(envs, games), opponent, seed=seed, duplicate=True, tablebase=tablebase,
                 cards_per_row=cards_per_row)
    if setup:  # the network's seat picks its face-up row with this setup net
        env.set_setup("net", setup)
    res = EvalResult(opponent, 0, 0, 0, 0)
    rep = RepetitionGuard(env.n)
    while res.games < games:
        b = env.observe()
        again = torch.from_numpy(rep.check(b.obs, b.seats)).to(device) if guard else None
        seg = Segments.from_offsets(b.offsets, device)
        logits, _ = model(torch.from_numpy(b.obs).to(device), torch.from_numpy(b.actions).to(device), seg)
        logp = masked_log_softmax(logits, seg)
        pick = logp.argmax(-1) if greedy else torch.distributions.Categorical(logits=logp).sample()
        if greedy and again is not None and again.any():
            pick = torch.where(again, torch.distributions.Categorical(logits=logp).sample(), pick)
        pick = pick.cpu().numpy()
        if tablebase:
            pick = np.where(b.table_choice >= 0, b.table_choice, pick)
        step = env.step(pick)
        rep.reset(step.done)
        for done, winner, seat in zip(step.done, step.winner, step.seat):
            if not done or res.games >= games:
                continue
            res.games += 1
            if winner < 0:
                res.draws += 1
            elif winner == seat:
                res.wins += 1
            else:
                res.losses += 1
    model.train()
    return res


@torch.no_grad()
def evaluate_models(model: PalaceNet, opponent: PalaceNet, games: int = 2000, device="cpu",
                    envs: int = 512, label: str = "model", seed: int = EVAL_SEED,
                    guard: bool = True, cards_per_row: int = 3) -> EvalResult:
    """``model`` against another network on duplicate deals, both greedy
    (with the repetition guard unless ``guard`` is False)."""
    import numpy as np

    from .model import act, select
    model.eval()
    opponent.eval()
    env = VecEnv(min(envs, games), "self", seed=seed, duplicate=True, cards_per_row=cards_per_row)
    res = EvalResult(label, 0, 0, 0, 0)
    rep = RepetitionGuard(env.n)
    while res.games < games:
        b = env.observe()
        again = rep.check(b.obs, b.seats) if guard else np.zeros(env.n, bool)
        mine = b.seats == b.homes
        pick = np.zeros(env.n, dtype=np.int64)
        for mask, net in ((mine, model), (~mine, opponent)):
            idx = np.flatnonzero(mask)
            if len(idx):
                o, a, off, _ = select(b.obs, b.actions, b.offsets, idx)
                pick[idx] = act(net, o, a, off, device, greedy=True, sample=again[idx])[0]
        step = env.step(pick)
        rep.reset(step.done)
        for done, winner, home in zip(step.done, step.winner, b.homes):
            if not done or res.games >= games:
                continue
            res.games += 1
            if winner < 0:
                res.draws += 1
            elif winner == home:
                res.wins += 1
            else:
                res.losses += 1
    model.train()
    return res
