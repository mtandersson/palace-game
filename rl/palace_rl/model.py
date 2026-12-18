"""Policy/value network and helpers for CSR-batched legal-action menus."""
from dataclasses import dataclass

import numpy as np
import torch
from torch import nn

from . import ACT_DIM, OBS_DIM


def pick_device(name: str = "auto") -> torch.device:
    """ROCm builds expose AMD GPUs through the ``cuda`` device type."""
    if name == "auto":
        name = "cuda" if torch.cuda.is_available() else "cpu"
    return torch.device(name)


@dataclass
class Segments:
    """Index helpers for ``n`` variable-length menus stored back to back."""

    owner: torch.Tensor  # (total,) decision index of each action row
    col: torch.Tensor    # (total,) position within its menu
    n: int
    width: int

    @staticmethod
    def from_torch(offsets: torch.Tensor) -> "Segments":
        """Same, from an offsets tensor already on the target device."""
        counts = offsets[1:] - offsets[:-1]
        n = len(counts)
        owner = torch.repeat_interleave(torch.arange(n, device=offsets.device), counts)
        col = torch.arange(int(offsets[-1]), device=offsets.device) - torch.repeat_interleave(offsets[:-1], counts)
        return Segments(owner, col, n, int(counts.max()) if n else 0)

    @staticmethod
    def from_offsets(offsets: np.ndarray, device) -> "Segments":
        counts = np.diff(offsets)
        owner = np.repeat(np.arange(len(counts)), counts)
        col = np.arange(offsets[-1]) - np.repeat(offsets[:-1], counts)
        return Segments(torch.as_tensor(owner, device=device), torch.as_tensor(col, device=device),
                        len(counts), int(counts.max()) if len(counts) else 0)

    def pad(self, flat: torch.Tensor, fill: float) -> torch.Tensor:
        out = flat.new_full((self.n, self.width), fill)
        out[self.owner, self.col] = flat
        return out


class PalaceNet(nn.Module):
    """Encode the state once; score each legal action against it.

    ``logit(a) = <f(state), g(action)> + b(action)``. The value head predicts
    the final result (+1/-1) from the deciding seat's public view.
    """

    def __init__(self, hidden: int = 256, layers: int = 2):
        super().__init__()
        self.hidden, self.layers = hidden, layers

        def mlp(inp):
            mods, width = [], inp
            for _ in range(layers):
                mods += [nn.Linear(width, hidden), nn.ReLU()]
                width = hidden
            return nn.Sequential(*mods)

        self.state = mlp(OBS_DIM)
        self.action = mlp(ACT_DIM)
        self.action_out = nn.Linear(hidden, hidden + 1)  # embedding + bias
        self.value = nn.Sequential(nn.Linear(hidden, hidden // 2), nn.ReLU(),
                                   nn.Linear(hidden // 2, 1), nn.Tanh())

    def forward(self, obs: torch.Tensor, actions: torch.Tensor, seg: Segments,
                action_index: torch.Tensor = None):
        """``actions`` holds one feature row per menu entry, or, with
        ``action_index``, a table of distinct rows that ``action_index`` maps
        each menu entry into. Menus repeat few distinct moves (on the order
        of a hundred per batch), so the table form is far cheaper."""
        s = self.state(obs)
        if action_index is None:
            actions, action_index = torch.unique(actions, dim=0, return_inverse=True)
        a = self.action_out(self.action(actions))[action_index]
        logits = (a[:, :-1] * s[seg.owner]).sum(-1) / self.hidden ** 0.5 + a[:, -1]
        return logits, self.value(s).squeeze(-1)

    def config(self) -> dict:
        return {"hidden": self.hidden, "layers": self.layers}


def masked_log_softmax(logits: torch.Tensor, seg: Segments) -> torch.Tensor:
    """(n, width) log-probabilities; padding is -inf."""
    return torch.log_softmax(seg.pad(logits, float("-inf")), dim=-1)


def save(path, model: PalaceNet, **extra):
    torch.save({"config": model.config(), "state_dict": model.state_dict(), **extra}, path)


def load(path, device="cpu") -> PalaceNet:
    ckpt = torch.load(path, map_location=device, weights_only=True)
    model = PalaceNet(**ckpt["config"]).to(device)
    model.load_state_dict(ckpt["state_dict"])
    return model


class Critic(nn.Module):
    """Training-only value function. It also reads the privileged state
    (concealed cards), which makes value targets far less noisy. Never used
    to choose moves."""

    def __init__(self, hidden: int = 512, layers: int = 3):
        super().__init__()
        from . import PRIV_DIM
        mods, width = [], OBS_DIM + PRIV_DIM
        for _ in range(layers):
            mods += [nn.Linear(width, hidden), nn.ReLU()]
            width = hidden
        self.net = nn.Sequential(*mods, nn.Linear(width, 1), nn.Tanh())

    def forward(self, obs: torch.Tensor, privileged: torch.Tensor) -> torch.Tensor:
        return self.net(torch.cat([obs, privileged], -1)).squeeze(-1)


def select(obs: np.ndarray, actions: np.ndarray, offsets: np.ndarray, idx: np.ndarray):
    """Rows ``idx`` of a CSR batch: (obs, actions, offsets, action row ids)."""
    starts, ends = offsets[idx], offsets[idx + 1]
    counts = ends - starts
    new_offsets = np.concatenate([[0], np.cumsum(counts)])
    rows = np.repeat(starts - new_offsets[:-1], counts) + np.arange(new_offsets[-1])
    return obs[idx], actions[rows], new_offsets, rows


@torch.no_grad()
def act(model: PalaceNet, obs: np.ndarray, actions: np.ndarray, offsets: np.ndarray, device,
        greedy: bool = False, sample: np.ndarray | None = None):
    """Choose one action per decision. Returns (choices, log-probs, values).
    With ``greedy``, rows flagged in ``sample`` are sampled instead (see
    RepetitionGuard)."""
    seg = Segments.from_offsets(offsets, device)
    logits, value = model(torch.from_numpy(obs).to(device), torch.from_numpy(actions).to(device), seg)
    logp = masked_log_softmax(logits, seg)
    if greedy:
        pick = logp.argmax(-1)
        if sample is not None and sample.any():
            drawn = torch.distributions.Categorical(logits=logp).sample()
            pick = torch.where(torch.from_numpy(sample).to(pick.device), drawn, pick)
    else:
        pick = torch.distributions.Categorical(logits=logp).sample()
    chosen = logp.gather(1, pick[:, None]).squeeze(1)
    return pick.cpu().numpy(), chosen.cpu().numpy(), value.cpu().numpy()


class RepetitionGuard:
    """Breaks greedy loops. Deterministic play from a repeated position
    repeats the same moves forever (e.g. play a run, pick up, play, pick up).
    A player who meets a position it has already seen this game, judged
    from its own observation (public information only), samples its move
    from the policy instead of taking the argmax."""

    def __init__(self, n: int):
        self.seen = [set() for _ in range(n)]

    def check(self, obs: np.ndarray, seats: np.ndarray) -> np.ndarray:
        """Flags rows (one decision per env) whose position was seen before."""
        out = np.zeros(len(obs), bool)
        for i, (row, seat) in enumerate(zip(obs, seats)):
            key = (int(seat), row.tobytes())
            out[i] = key in self.seen[i]
            self.seen[i].add(key)
        return out

    def reset(self, done) -> None:
        for i in np.flatnonzero(done):
            self.seen[i].clear()
