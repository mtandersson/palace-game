"""Render a training run as an animation of the network taking shape.

Each frame is one checkpoint:
  - the state encoder drawn as a graph (inputs grouped by zone, hidden
    layers as columns of units), showing its strongest connections; edge
    colour is the sign (red +, blue -) and opacity the magnitude
  - the first layer as a zone × rank heatmap of mean |weight|
  - the training curves up to that point (agreement with the expert,
    and evaluation scores when available)

    nix develop .#rl -c python rl/timelapse.py rl/runs/<name>            # GIF
    nix develop .#rl -c python rl/timelapse.py rl/runs/<name> --mp4      # needs ffmpeg
"""
import argparse
import json
import re
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402
import numpy as np  # noqa: E402
import torch  # noqa: E402
from matplotlib.animation import FFMpegWriter, PillowWriter  # noqa: E402
from matplotlib.collections import LineCollection  # noqa: E402

from palace_rl.viz import RANKS, ZONES  # noqa: E402

EXTRA_INPUTS = ["pile top", "pile/stock", "counts", "zone", "rules"]
EXTRA_SPANS = [(91, 105), (105, 109), (109, 116), (116, 119), (119, 121)]


def checkpoints(run: Path):
    found = []
    for p in run.glob("epoch*.pt"):
        m = re.match(r"epoch(\d+)\.pt", p.name)
        if m:
            found.append((int(m.group(1)), p))
    return sorted(found)


def linear_weights(state_dict):
    """Weights of the state encoder's Linear layers, input side first."""
    keys = sorted((k for k in state_dict if k.startswith("state.") and k.endswith(".weight")),
                  key=lambda k: int(k.split(".")[1]))
    return [state_dict[k].float().numpy() for k in keys]


def layout(widths, height=1.0):
    """x, y positions of every node; column i holds widths[i] nodes."""
    cols = []
    for i, w in enumerate(widths):
        y = np.linspace(0.02, height - 0.02, w) if w > 1 else np.array([height / 2])
        cols.append(np.stack([np.full(w, float(i)), y[::-1]], 1))
    return cols


def draw_graph(ax, weights, edges_per_layer=700, unit_cap=64):
    """Strongest edges only, and at most ``unit_cap`` units per hidden layer
    (the most connected ones), so the picture stays readable."""
    ax.clear()
    keep = [np.arange(weights[0].shape[1])]
    for w in weights:
        strength = np.abs(w[:, keep[-1]]).sum(1)
        keep.append(np.sort(np.argsort(-strength)[:unit_cap]))
    widths = [len(k) for k in keep]
    pos = layout(widths)
    segs, colors = [], []
    for li, w in enumerate(weights):
        sub = w[np.ix_(keep[li + 1], keep[li])]
        flat = np.argsort(-np.abs(sub), axis=None)[:edges_per_layer]
        scale = np.abs(sub).max() or 1.0
        for f in flat:
            o, i = np.unravel_index(f, sub.shape)
            segs.append([pos[li][i], pos[li + 1][o]])
            v = sub[o, i] / scale
            colors.append((0.85, 0.2, 0.15, abs(v) ** 1.5) if v > 0 else (0.15, 0.35, 0.85, abs(v) ** 1.5))
    ax.add_collection(LineCollection(segs, colors=colors, linewidths=0.6))
    for li, p in enumerate(pos):
        ax.scatter(p[:, 0], p[:, 1], s=4 if li == 0 else 8, c="k", zorder=3)
    # Label input groups on the left.
    inp = pos[0][:, 1]
    for zi, name in enumerate(ZONES):
        ax.text(-0.08, inp[zi * 13 + 6], name, ha="right", va="center", fontsize=7)
    for name, (a, b) in zip(EXTRA_INPUTS, EXTRA_SPANS):
        ax.text(-0.08, inp[(a + b - 1) // 2], name, ha="right", va="center", fontsize=7, color="0.4")
    ax.set_xlim(-0.9, len(pos) - 0.8)
    ax.set_ylim(-0.02, 1.02)
    ax.axis("off")
    names = ["inputs"] + [f"hidden {i + 1}" for i in range(len(weights))]
    for i, name in enumerate(names):
        ax.text(i, 1.04, name, ha="center", fontsize=8)


class Frame:
    """One figure, redrawn per checkpoint: graph, heatmap and curves."""

    def __init__(self, title: str):
        self.title = title
        self.fig = plt.figure(figsize=(14, 7.5))
        grid = self.fig.add_gridspec(2, 2, width_ratios=[1.6, 1], height_ratios=[1, 1], wspace=0.25, hspace=0.35)
        self.graph = self.fig.add_subplot(grid[:, 0])
        self.heat = self.fig.add_subplot(grid[0, 1])
        self.curve = self.fig.add_subplot(grid[1, 1])

    def draw(self, epoch, path, metrics, last_epoch, vmax=None):
        weights = linear_weights(torch.load(path, map_location="cpu", weights_only=True)["state_dict"])
        draw_graph(self.graph, weights)
        self.fig.suptitle(f"{self.title} — epoch {epoch}", fontsize=13)

        ax = self.heat
        ax.clear()
        imp = np.abs(weights[0][:, :91]).mean(0).reshape(len(ZONES), 13)
        ax.imshow(imp, cmap="viridis", vmin=0, vmax=vmax or imp.max(), aspect="auto")
        ax.set_xticks(range(13), RANKS, fontsize=7)
        ax.set_yticks(range(len(ZONES)), ZONES, fontsize=7)
        ax.set_title("first layer: what the network looks at", fontsize=9)

        ax = self.curve
        ax.clear()
        seen = [m for m in metrics if m["epoch"] <= epoch]
        if seen:
            ep = [m["epoch"] for m in seen]
            if any("val_acc" in m for m in seen):
                ax.plot(ep, [m.get("val_acc", np.nan) for m in seen], label="agrees with expert")
            for key, label in (("score_easy", "score vs Easy"), ("score_medium", "score vs Medium"),
                               ("score_hard", "score vs Hard"), ("score_self", "score vs past self")):
                pts = [(m["epoch"], m[key]) for m in seen if key in m]
                if pts:
                    ax.plot(*zip(*pts), "o-", label=label)
            ax.legend(fontsize=7, loc="lower right")
        ax.axhline(0.5, color="0.7", lw=0.8, ls="--")
        ax.set_xlim(0, last_epoch + 1)
        ax.set_ylim(0, 1)
        ax.set_xlabel("epoch", fontsize=8)


def read_metrics(run: Path):
    path = run / "metrics.jsonl"
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def first_layer_scale(path) -> float:
    w = linear_weights(torch.load(path, map_location="cpu", weights_only=True)["state_dict"])[0]
    return float(np.abs(w[:, :91]).mean(0).max())


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("run", type=Path)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--fps", type=float, default=4)
    ap.add_argument("--mp4", action="store_true")
    args = ap.parse_args()

    ckpts = checkpoints(args.run)
    if not ckpts:
        raise SystemExit(f"no epochNNN.pt checkpoints in {args.run}")
    metrics = read_metrics(args.run)
    out = args.out or args.run / ("timelapse.mp4" if args.mp4 else "timelapse.gif")
    frame = Frame(args.run.name)
    vmax = first_layer_scale(ckpts[-1][1])
    writer = FFMpegWriter(fps=args.fps) if args.mp4 else PillowWriter(fps=args.fps)
    with writer.saving(frame.fig, str(out), dpi=90):
        for epoch, path in ckpts:
            frame.draw(epoch, path, metrics, ckpts[-1][0], vmax)
            writer.grab_frame()
    print(f"wrote {out} ({len(ckpts)} frames)")


if __name__ == "__main__":
    main()
