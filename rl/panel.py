"""Overfitting check: a checkpoint against a fixed panel that never moves
with the ladder: Medium on the same 4,000 deals every time (3 and 4 cards
per row), plus early champions. Self-play can learn to beat only its recent predecessors; a drop
against this panel beyond the margin is the warning sign.

Usage: python rl/panel.py [--check] CHECKPOINT [CHECKPOINT ...]
Appends to rl/runs/panel.jsonl. With --check, exits 1 if the last checkpoint
scores below the mean of earlier panel values in any column by more than
the 95% margin of the difference.
"""
import json
import sys
import time
from pathlib import Path

from palace_rl.evaluate import EVAL_SEED, evaluate, evaluate_models
from palace_rl.model import load, pick_device

PANEL_SEED = EVAL_SEED + (20 << 32)  # fixed: the same deals for every checkpoint
OLD = ["ladder-000", "ladder-003", "ladder-006"]
RUNS = Path(__file__).parent / "runs"

check = "--check" in sys.argv
paths = [a for a in sys.argv[1:] if not a.startswith("--")]
history = [json.loads(l) for l in (RUNS / "panel.jsonl").read_text().splitlines()] if (RUNS / "panel.jsonl").exists() else []
dev = pick_device()
for path in paths:
    m = load(path, dev)
    row = {"time": time.strftime("%Y-%m-%d %H:%M:%S"), "checkpoint": path}
    r = evaluate(m, "medium", 4000, dev, seed=PANEL_SEED)
    row["medium"] = [r.score, r.ci95]
    parts = [f"medium {r.score:.1%} ±{r.ci95:.1%}"]
    r = evaluate(m, "medium", 4000, dev, seed=PANEL_SEED, cards_per_row=4)
    row["medium4"] = [r.score, r.ci95]
    parts.append(f"medium-4row {r.score:.1%}")
    for k, name in enumerate(OLD):
        r = evaluate_models(m, load(RUNS / f"{name}.pt", dev), 4000, dev, label=name, seed=PANEL_SEED + (k + 1) * (1 << 24))
        row[name] = [r.score, r.ci95]
        parts.append(f"{name} {r.score:.1%}")
    print(f"{path}: " + "  ".join(parts), flush=True)
    with open(RUNS / "panel.jsonl", "a") as f:
        f.write(json.dumps(row) + "\n")

if check and paths:
    last = row
    worst = []
    for col in ["medium", "medium4"] + OLD:
        prev = [h[col] for h in history if col in h and h["checkpoint"] != last["checkpoint"]
                and Path(h["checkpoint"]).name != f"{col}.pt"]
        if not prev:
            continue
        # The mean of earlier values (the max of several noisy values is biased up).
        ref = sum(v[0] for v in prev) / len(prev)
        ref_ci = (sum(v[1] ** 2 for v in prev) ** 0.5) / len(prev)
        margin = (ref_ci ** 2 + last[col][1] ** 2) ** 0.5
        if last[col][0] < ref - margin:
            worst.append(f"{col}: {last[col][0]:.1%} < earlier mean {ref:.1%} - {margin:.1%}")
    if worst:
        print("PANEL REGRESSION (overfitting warning): " + "; ".join(worst))
        sys.exit(1)
    print("panel ok: no column dropped beyond the margin")
