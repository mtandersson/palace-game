"""Champion gate for the self-play ladder.

A challenger replaces the current champion only if it beats it by more than
the margin of error (95%) over fresh duplicate deals, and does not lose
(beyond the margin) to the earlier champions still on the ladder; the
latter guards against strength going in circles (A > B > C > A).

    nix develop .#rl-rocm -c python rl/gate.py rl/runs/ppo-3/epoch120.pt
    nix develop .#rl-rocm -c python rl/gate.py --init rl/runs/best.pt     # first champion

The ladder lives in rl/runs/ladder.json; the champion is copied to
rl/runs/champion.pt. Every gate uses deals never used before.
"""
import argparse
import json
import shutil
import time
from pathlib import Path

from palace_rl.evaluate import EVAL_SEED, EvalResult, evaluate_models
from palace_rl.model import load, pick_device

RUNS = Path(__file__).parent / "runs"
LADDER = RUNS / "ladder.json"
GATE_SEED = EVAL_SEED + (1 << 32)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("challenger", type=Path, nargs="?")
    ap.add_argument("--init", type=Path, help="start a new ladder with this champion")
    ap.add_argument("--games", type=int, default=4000)
    ap.add_argument("--history", type=int, default=2, help="earlier champions the challenger must not lose to")
    ap.add_argument("--device", default="auto")
    ap.add_argument("--four-frac", type=float, default=0.0,
                    help="share of the deals played with 4 cards per row (rest: 3)")
    args = ap.parse_args()

    if args.init:
        rung = RUNS / "ladder-000.pt"
        shutil.copyfile(args.init, rung)
        shutil.copyfile(args.init, RUNS / "champion.pt")
        LADDER.write_text(json.dumps({"gates": 0, "champions": [
            {"file": str(rung), "source": str(args.init.resolve()), "time": time.strftime("%Y-%m-%d %H:%M:%S")}]},
            indent=2))
        print(f"ladder started with {args.init}")
        return

    ladder = json.loads(LADDER.read_text())
    device = pick_device(args.device)
    challenger = load(args.challenger, device)
    seed = GATE_SEED + ladder["gates"] * (1 << 24)
    ladder["gates"] += 1
    LADDER.write_text(json.dumps(ladder, indent=2))  # never reuse these deals

    champs = ladder["champions"]
    results = []
    for k, champ in enumerate(reversed(champs[-(args.history + 1):])):
        opponent, label = load(champ["file"], device), Path(champ["file"]).stem
        r = EvalResult(label, 0, 0, 0, 0)
        four = round(args.games * args.four_frac)
        for size, games, off in ((3, args.games - four, 0), (4, four, 1 << 19)):
            if games:
                part = evaluate_models(challenger, opponent, games, device, label=label,
                                       seed=seed + k * (1 << 20) + off, cards_per_row=size)
                r.games, r.wins, r.losses, r.draws = (r.games + part.games, r.wins + part.wins,
                                                      r.losses + part.losses, r.draws + part.draws)
        results.append(r)
        print(f"{args.challenger} {r}")
    beats_champion = results[0].score > 0.5 + results[0].ci95
    holds_history = all(r.score >= 0.5 - r.ci95 for r in results[1:])
    promoted = beats_champion and holds_history
    entry = {"time": time.strftime("%Y-%m-%d %H:%M:%S"), "challenger": str(args.challenger.resolve()),
             "results": [{"vs": r.opponent, "score": r.score, "ci95": r.ci95, "wins": r.wins,
                          "losses": r.losses, "draws": r.draws} for r in results],
             "promoted": promoted}
    ladder.setdefault("history", []).append(entry)
    if promoted:
        rung = RUNS / f"ladder-{len(champs):03d}.pt"
        shutil.copyfile(args.challenger, rung)
        shutil.copyfile(args.challenger, RUNS / "champion.pt")
        # The champion is the best checkpoint: beats all earlier ones head-to-head.
        shutil.copyfile(args.challenger, RUNS / "best.pt")
        (RUNS / "best.json").write_text(json.dumps({"file": str(args.challenger), "champion": len(champs),
            "promoted": entry["time"], "gate": entry["results"]}, indent=2))
        champs.append({"file": str(rung), "source": str(args.challenger.resolve()), "time": entry["time"]})
    LADDER.write_text(json.dumps(ladder, indent=2))
    print("PROMOTED: new champion" if promoted else
          f"not promoted (beats champion: {beats_champion}, holds against earlier: {holds_history})")


if __name__ == "__main__":
    main()
