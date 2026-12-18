"""Evaluate a checkpoint on duplicate deals and append the result to
rl/runs/evals.jsonl.

Hard thinks for up to 75 ms of wall-clock time per searched move, so its
strength depends on free CPU. For a fair Hard check run nothing else heavy
and keep parallel games low (default 8 for hard):

    nix develop .#rl -c python rl/eval.py rl/runs/best.pt --opponent hard --games 1000
    nix develop .#rl -c python rl/eval.py rl/runs/best.pt --opponent medium --games 4000

``hard`` plays without the endgame table; ``hard-table`` loads it (from
PALACE_TABLEBASE or target/palace-tablebase/… relative to the working
directory), like the desktop app. Hard logs each table move to stderr.
"""
import argparse
import json
import time
from pathlib import Path

import torch

from palace_rl.evaluate import EVAL_SEED, evaluate
from palace_rl.model import load, pick_device


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("checkpoint", type=Path)
    ap.add_argument("--opponent", default="medium", choices=["random", "easy", "medium", "hard", "hard-table"])
    ap.add_argument("--games", type=int, default=2000)
    ap.add_argument("--envs", type=int, help="parallel games (default: 8 for hard, 512 otherwise)")
    ap.add_argument("--seed", type=int, default=EVAL_SEED)
    ap.add_argument("--device", default="cpu")
    ap.add_argument("--setup", help="setup network (.palset) for the learned bot's face-up row; default: deep")
    ap.add_argument("--tablebase", action="store_true", help="the learned bot also plays the endgame table's moves")
    args = ap.parse_args()

    torch.set_num_threads(2)
    envs = args.envs or (8 if args.opponent.startswith("hard") else 512)
    device = pick_device(args.device)
    model = load(args.checkpoint, device)
    t0 = time.perf_counter()
    r = evaluate(model, args.opponent, args.games, device, envs=envs, seed=args.seed, tablebase=args.tablebase,
                 setup=args.setup)
    secs = time.perf_counter() - t0
    print(f"{args.checkpoint}{' + table' if args.tablebase else ''}{' + setup ' + args.setup if args.setup else ''}: {r}  ({secs:.0f}s, {envs} parallel)")
    row = {"time": time.strftime("%Y-%m-%d %H:%M:%S"), "checkpoint": str(args.checkpoint),
           "resolved": str(args.checkpoint.resolve()), "opponent": args.opponent, "games": r.games,
           "wins": r.wins, "losses": r.losses, "draws": r.draws, "score": r.score, "ci95": r.ci95,
           "envs": envs, "seed": args.seed, "seconds": secs, "learner_tablebase": args.tablebase, "setup": args.setup}
    out = Path(__file__).parent / "runs" / "evals.jsonl"
    with open(out, "a") as f:
        f.write(json.dumps(row) + "\n")


if __name__ == "__main__":
    main()
