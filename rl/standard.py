"""Run from repository root in the rl-rocm shell. Resume at round boundaries."""
import json
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

ROOT = Path("rl/runs/standard")


def duel(candidate, opponent, start, count, table=False):
    out = subprocess.check_output(["target/release/palace-rl-bench", "standard",
                                   candidate, opponent, str(start), str(count)] + (["--table"] if table else []), text=True)
    rows = [list(map(int, line.split())) for line in out.splitlines()]
    if sorted(r[0] for r in rows) != list(range(start, start + count)):
        raise ValueError("incomplete paired deals")
    pairs = [(a + b) / 4 for _, a, b, *_ in rows]
    outcomes = [x for row in rows for x in row[1:3]]
    truncated = sum(row[3] for row in rows)
    hits = sum(row[4] for row in rows) if table else 0
    if table and count >= 2000 and not hits:
        raise RuntimeError("no table recommendations used")
    return dict(table_moves=hits, vs=str(opponent), seed=start, score=statistics.mean(pairs),
                ci=1.96 * statistics.stdev(pairs) / count ** .5,
                wins=outcomes.count(2), draws=outcomes.count(1), losses=outcomes.count(0),
                repetitions=outcomes.count(1) - truncated, truncated=truncated)


def record(path, results):
    data = json.dumps(results, indent=2)
    print(data, flush=True)
    tmp = path.with_suffix(".tmp")
    tmp.write_text(data)
    tmp.replace(path)


def log_result(title, results, decision):
    path = Path("RL_LOG.md")
    heading = "## Standard PPO " + title
    if heading in path.read_text().splitlines():
        return
    with path.open("a") as log:
        print(f"\n{heading}\n", file=log)
        for r in results:
            print(f"- Against {r['vs']} from seed {r['seed']}, {r['score']:.2%} ± {r['ci']:.2%} "
                  f"({r['wins']} wins, {r['losses']} losses, {r['draws']} draws, "
                  f"{r['draws'] - r['truncated']} by repetition, {r['truncated']} truncated). "
                  f"Candidate table moves {r.get('table_moves', 0)}.", file=log)
        print(f"\n{decision}", file=log)


def main():
    table = sys.argv[1:] == ["--table"]
    if sys.argv[1:] and not table:
        raise SystemExit("usage: standard.py [--table]")
    root = ROOT / "threefold" if table else ROOT
    root.mkdir(exist_ok=True, parents=True)
    label = "threefold " if table else ""
    base = root / "base.pt"
    if table:
        exported = root / "base.palnet"
        subprocess.run([sys.executable, "rl/export.py", "--half", base, exported], check=True)
    champions = [(base, exported if table else "house")]
    failed = 0
    for n in range(1, 11):
        run = root / f"round{n}"
        model = run / "final.pt"
        net = run / "policy.palnet"
        gate = run / "gate.json"
        if not model.exists():
            subprocess.run([sys.executable, "rl/train_ppo.py", "--rules", "standard",
                            "--init", champions[-1][0], "--name", str(run.relative_to(ROOT)), "--seed", str(n + (100 if table else 0)),
                            *(["--standard-table"] if table else []),
                            "--self-envs", "1536", "--past-envs", "512", "--easy-envs", "128",
                            "--entropy", "0.003", "--pool-from", *[c[0] for c in champions[-3:]]],
                           check=True)
        if not gate.exists():
            if table:
                metrics = (run / "metrics.jsonl").read_text().splitlines()
                moves = sum(json.loads(line)["table_moves"] for line in metrics)
                if moves == 0:
                    raise RuntimeError("no learner table moves during training")
                print(f"{run.name} learner table moves {moves}", flush=True)
            subprocess.run([sys.executable, "rl/export.py", "--half", model, net], check=True)
            results = [duel(net, opp, (1 << (57 if table else 56)) + n * 10000, 2000, table)
                       for _, opp in reversed(champions[-3:])]
            record(gate, results)
        results = json.loads(gate.read_text())
        if (results[0]["score"] - results[0]["ci"] > .5 and
                all(r["score"] + r["ci"] >= .5 for r in results[1:])):
            champions.append((model, net))
            failed = 0
            log_result(label + run.name, results, "Promoted.")
        else:
            log_result(label + run.name, results, "Not promoted.")
            failed += 1
            if failed == 2:
                break
    if len(champions) == 1 and not table:
        print("No promotion")
        return
    winner = champions[-1][1]
    final = root / "final.json"
    if not final.exists():
        record(final, dict(winner=str(winner), results=[
            duel(winner, opp, 1 << (59 if table else 58), 5000, table) for opp in ("easy", "house")]))
    report = json.loads(final.read_text())
    if report["winner"] == str(winner) and all(r["score"] - r["ci"] > .5 for r in report["results"]):
        shutil.copyfile(winner, "assets/neural/standard.palnet")
        log_result(label + "final", report["results"], f"Qualified {winner}.")
        print("Qualified", winner)
    else:
        log_result(label + "final", report["results"], f"Rejected {winner}.")
        print("Failed final test")


if __name__ == "__main__":
    main()
