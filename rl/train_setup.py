"""Learn the face-up row choice (M6), with the play network fixed.

The home seat of each game picks a random candidate row; the other seat uses
Hard's "deep" row. The champion play network plays both seats (greedy with
the repetition guard). A small network then learns the expected result of
(pool, row) from the seat's own cards, and picks the best row.

  collect: python rl/train_setup.py collect --games 300000
  fit:     python rl/train_setup.py fit
  eval:    python rl/train_setup.py eval --games 4000        (vs deep, duplicate)
           python rl/train_setup.py eval --mode random       (scale check)

Data and the network live in rl/runs/setup/.
"""
import argparse
import math
import struct
import time
from pathlib import Path

import numpy as np
import torch
from torch import nn

from palace_rl import SETUP_DIM, VecEnv
from palace_rl.evaluate import EVAL_SEED
from palace_rl.model import RepetitionGuard, act, load, pick_device

OUT = Path("rl/runs/setup")
# Training deals never overlap evaluation deals (EVAL_SEED and above).
COLLECT_SEED = 1 << 36


def play(env: VecEnv, model, device, games: int, on_done):
    """The network plays its seat (both seats under self-play) until
    ``games`` games finished. A built-in opponent plays inside the env."""
    guard = RepetitionGuard(env.n)
    finished, t0 = 0, time.time()
    while finished < games:
        b = env.observe()
        again = guard.check(b.obs, b.seats)
        pick = act(model, b.obs, b.actions, b.offsets, device, greedy=True, sample=again)[0]
        homes = b.homes.copy()
        r = env.step(pick)
        guard.reset(r.done)
        done = np.flatnonzero(r.done)
        if len(done):
            on_done(done, r, homes)
            finished += len(done)
            if finished // 20000 != (finished - len(done)) // 20000:
                print(f"  {finished:,} games  {finished / (time.time() - t0):.0f}/s", flush=True)


def collect(args, model, device):
    OUT.mkdir(parents=True, exist_ok=True)
    xs, ys = [], []
    opponents = args.opponents.split(",")
    for k, opp in enumerate(opponents):
        env = VecEnv(args.envs, opp, seed=COLLECT_SEED + args.part * (1 << 30) + k * (1 << 26))
        if args.collect_mode == "explore":
            env.set_setup("explore", OUT / "setup.palset", args.explore)
        else:
            env.set_setup("random")

        def on_done(done, r, homes, env=env):
            feats = env.setup_records()[done]
            w = r.winner[done]
            y = np.where(w < 0, 0.0, np.where(w == homes[done], 1.0, -1.0))
            xs.append(feats.copy())
            ys.append(y.astype(np.float32))

        print(f"collecting {args.games // len(opponents):,} games vs {opp}")
        play(env, model, device, args.games // len(opponents), on_done)
    path = OUT / f"data-{args.part:02d}.npz"
    np.savez_compressed(path, x=np.concatenate(xs), y=np.concatenate(ys))
    print(f"saved {sum(len(y) for y in ys):,} games to {path}")


class SetupValue(nn.Module):
    def __init__(self, hidden=128, layers=2):
        super().__init__()
        self.hidden, self.layers = hidden, layers
        mods, w = [], SETUP_DIM
        for _ in range(layers):
            mods += [nn.Linear(w, hidden), nn.ReLU()]
            w = hidden
        self.body = nn.Sequential(*mods)
        self.out = nn.Linear(hidden, 1)

    def forward(self, x):
        return self.out(self.body(x)).squeeze(-1)


def fit(args, device):
    parts = sorted(OUT.glob("data-*.npz"))
    x = np.concatenate([np.load(p)["x"] for p in parts])
    y = np.concatenate([np.load(p)["y"] for p in parts])
    n = len(y)
    rng = np.random.default_rng(0)
    perm = rng.permutation(n)
    val = perm[: n // 10]
    tr = perm[n // 10:]
    X, Y = torch.from_numpy(x).to(device), torch.from_numpy(y).to(device)
    net = SetupValue(args.hidden, args.layers).to(device)
    opt = torch.optim.AdamW(net.parameters(), lr=1e-3, weight_decay=1e-4)
    base = float(((Y[val] - Y[tr].mean()) ** 2).mean())
    print(f"{n:,} games from {len(parts)} parts; mean result {y.mean():+.3f}; baseline val MSE {base:.4f}")
    best = (math.inf, None)
    for epoch in range(args.epochs):
        net.train()
        idx = torch.from_numpy(rng.permutation(tr)).to(device)
        for i in range(0, len(idx), 4096):
            j = idx[i:i + 4096]
            loss = ((net(X[j]) - Y[j]) ** 2).mean()
            opt.zero_grad()
            loss.backward()
            opt.step()
        net.eval()
        with torch.no_grad():
            v = float(((net(X[val]) - Y[val]) ** 2).mean())
        if v < best[0]:
            best = (v, {k: t.clone() for k, t in net.state_dict().items()})
        if epoch % 5 == 0 or epoch == args.epochs - 1:
            print(f"epoch {epoch:3d}  val MSE {v:.4f}  (baseline {base:.4f}, explained {1 - v / base:.2%})")
    net.load_state_dict(best[1])
    net = net.cpu()
    torch.save({"config": {"hidden": net.hidden, "layers": net.layers}, "state_dict": net.state_dict()}, OUT / "setup.pt")
    linears = [l for l in net.body if isinstance(l, nn.Linear)] + [net.out]
    with open(OUT / "setup.palset", "wb") as f:
        f.write(b"PALSET1\0" + struct.pack("<3I", net.hidden, net.layers, SETUP_DIM))
        for l in linears:
            f.write(l.weight.detach().numpy().astype("<f4").tobytes())
            f.write(l.bias.detach().numpy().astype("<f4").tobytes())
    print(f"best val MSE {best[0]:.4f}; wrote {OUT / 'setup.palset'}")


def evaluate(args, model, device):
    env = VecEnv(args.envs, "self", seed=args.seed, duplicate=True)
    mine = args.setup or (OUT / "setup.palset")
    env.set_setup(args.mode, mine if args.mode == "net" else None, other=args.against)
    res = [0, 0, 0]

    def on_done(done, r, homes):
        for i in done:
            w = r.winner[i]
            res[2 if w < 0 else (0 if w == homes[i] else 1)] += 1

    play(env, model, device, args.games, on_done)
    n = sum(res)
    p = (res[0] + 0.5 * res[2]) / n
    ci = 1.96 * math.sqrt(p * (1 - p) / n)
    print(f"setup {mine if args.mode == 'net' else args.mode} vs {args.against or 'deep'} ({args.player} plays both seats): {p:.1%} ± {ci:.1%}  W/L/D {res[0]}/{res[1]}/{res[2]}  ({n} games)")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["collect", "fit", "eval"])
    ap.add_argument("--player", default="rl/runs/ladder-007.pt")
    ap.add_argument("--games", type=int, default=300_000)
    ap.add_argument("--envs", type=int, default=2048)
    ap.add_argument("--part", type=int, default=0)
    ap.add_argument("--collect-mode", default="random", choices=["random", "explore"],
                    help="explore: the current setup net's row, or a random one with --explore")
    ap.add_argument("--explore", type=float, default=0.5)
    ap.add_argument("--opponents", default="self",
                    help="comma list of the other seat's player: self (the network), medium, easy")
    ap.add_argument("--out", default="rl/runs/setup", help="data and network folder")
    ap.add_argument("--hidden", type=int, default=128)
    ap.add_argument("--layers", type=int, default=2)
    ap.add_argument("--epochs", type=int, default=60)
    ap.add_argument("--mode", default="net", choices=["net", "random", "deep"])
    ap.add_argument("--setup", help="eval: setup network for the home seat (default: OUT/setup.palset)")
    ap.add_argument("--against", help="eval: setup network for the other seat (default: deep)")
    ap.add_argument("--seed", type=int, default=EVAL_SEED + (7 << 32))
    ap.add_argument("--device", default=None)
    args = ap.parse_args()
    global OUT
    OUT = Path(args.out)
    device = args.device or pick_device()
    torch.set_num_threads(4)
    if args.cmd == "fit":
        fit(args, device)
        return
    model = load(args.player, device)
    model.eval()
    with torch.no_grad():
        (collect if args.cmd == "collect" else evaluate)(args, model, device)


if __name__ == "__main__":
    main()
