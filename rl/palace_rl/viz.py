"""Figures for TensorBoard: what the network looks at and what it prefers."""
import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402
import numpy as np  # noqa: E402

RANKS = ["2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A"]
SHORT = "23456789TJQKA"
ZONES = ["my hand", "my face-up", "opp face-up", "pile", "cleared", "opp known hand", "unseen"]
KINDS = ["hand", "face-up", "blind", "gamble", "pick up", "pass"]


def first_layer_figure(weight: np.ndarray, units: int = 16):
    """``weight`` is the state encoder's first Linear weight (hidden, OBS_DIM).

    Left: mean |w| per zone × rank input (what the whole layer attends to).
    Right: signed weights of the ``units`` most strongly connected units.
    """
    zr = weight[:, : len(ZONES) * 13]
    importance = np.abs(zr).mean(0).reshape(len(ZONES), 13)
    strongest = np.argsort(-np.abs(zr).sum(1))[:units]
    fig = plt.figure(figsize=(14, 6), constrained_layout=True)
    grid = fig.add_gridspec(4, 2 + units // 4)
    ax = fig.add_subplot(grid[:, :2])
    im = ax.imshow(importance, cmap="viridis", aspect="auto")
    ax.set_xticks(range(13), RANKS)
    ax.set_yticks(range(len(ZONES)), ZONES)
    ax.set_title("first layer: mean |weight| per input")
    fig.colorbar(im, ax=ax, shrink=0.8)
    lim = np.abs(zr[strongest]).max() or 1.0
    for k, unit in enumerate(strongest):
        a = fig.add_subplot(grid[k % 4, 2 + k // 4])
        a.imshow(zr[unit].reshape(len(ZONES), 13), cmap="RdBu_r", vmin=-lim, vmax=lim, aspect="auto")
        a.set_xticks([])
        a.set_yticks([])
        a.set_title(f"unit {unit}", fontsize=7)
    return fig


def describe_action(row: np.ndarray) -> str:
    kind = KINDS[int(np.argmax(row[:6]))]
    if kind in ("hand", "face-up"):
        counts = np.round(row[6:19] * 4).astype(int)
        cards = " ".join(RANKS[r] if c == 1 else f"{c}×{RANKS[r]}" for r, c in enumerate(counts) if c)
        return f"{kind}: {cards}"
    if kind == "blind":
        return f"blind #{int(np.argmax(row[-8:])) + 1}"
    return kind


def describe_state(obs: np.ndarray) -> str:
    def cards(z):
        counts = np.round(obs[z * 13:(z + 1) * 13] * 4).astype(int)
        return "".join(SHORT[r] * c for r, c in enumerate(counts)) or "-"
    top = np.argmax(obs[91:105])
    return f"hand {cards(0)} | up {cards(1)} | pile top {RANKS[top] if top < 13 else '-'}"


def reference_figure(cases):
    """``cases``: list of (obs row, action rows, probabilities, value, expert index)."""
    n = len(cases)
    fig, axes = plt.subplots(n, 1, figsize=(10, 2.1 * n), constrained_layout=True)
    for ax, (obs, acts, probs, value, expert) in zip(np.atleast_1d(axes), cases):
        order = np.argsort(-probs)[:8]
        labels = [describe_action(acts[i]) + (" ★" if i == expert else "") for i in order]
        colors = ["tab:orange" if i == expert else "tab:blue" for i in order]
        ax.barh(range(len(order)), probs[order], color=colors)
        ax.set_yticks(range(len(order)), labels, fontsize=8)
        ax.invert_yaxis()
        ax.set_xlim(0, 1)
        ax.set_title(f"{describe_state(obs)}   value {value:+.2f}", fontsize=8)
    return fig
