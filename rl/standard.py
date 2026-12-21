"""Run from repository root in the rl-rocm shell. Resume at round boundaries."""
import json
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

ROOT = Path("rl/runs/standard")


def duel(candidate, opponent, start, count):
    out = subprocess.check_output(["target/release/palace-rl-bench", "standard",
                                   candidate, opponent, str(start), str(count)], text=True)
    rows = [list(map(int, line.split())) for line in out.splitlines()]
    if sorted(r[0] for r in rows) != list(range(start, start + count)):
        raise ValueError("incomplete paired deals")
    pairs = [(a + b) / 4 for _, a, b, _ in rows]
    outcomes = [x for row in rows for x in row[1:3]]
    return dict(vs=str(opponent), seed=start, score=statistics.mean(pairs),
                ci=1.96 * statistics.stdev(pairs) / count ** .5,
                wins=outcomes.count(2), draws=outcomes.count(1), losses=outcomes.count(0),
                truncated=sum(row[3] for row in rows))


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
                  f"{r['truncated']} truncated).", file=log)
        print(f"\n{decision}", file=log)


def main():
    base = ROOT / "base.pt"
    champions = [(base, "house")]
    failed = 0
    for n in range(1, 11):
        run = ROOT / f"round{n}"
        model = run / "final.pt"
        net = run / "policy.palnet"
        gate = run / "gate.json"
        if not model.exists():
            subprocess.run([sys.executable, "rl/train_ppo.py", "--rules", "standard",
                            "--init", champions[-1][0], "--name", run.name, "--seed", str(n),
                            "--self-envs", "1536", "--past-envs", "512", "--easy-envs", "128",
                            "--entropy", "0.003", "--pool-from", *[c[0] for c in champions[-3:]]],
                           check=True)
        if not gate.exists():
            subprocess.run([sys.executable, "rl/export.py", "--half", model, net], check=True)
            results = [duel(net, opp, (1 << 56) + n * 10000, 2000)
                       for _, opp in reversed(champions[-3:])]
            record(gate, results)
        results = json.loads(gate.read_text())
        if (results[0]["score"] - results[0]["ci"] > .5 and
                all(r["score"] + r["ci"] >= .5 for r in results[1:])):
            champions.append((model, net))
            failed = 0
            log_result(run.name, results, "Promoted.")
        else:
            log_result(run.name, results, "Not promoted.")
            failed += 1
            if failed == 2:
                break
    if len(champions) == 1:
        print("No promotion")
        return
    winner = champions[-1][1]
    final = ROOT / "final.json"
    if not final.exists():
        record(final, dict(winner=str(winner), results=[
            duel(winner, opp, 1 << 58, 5000) for opp in ("easy", "house")]))
    report = json.loads(final.read_text())
    if report["winner"] == str(winner) and all(r["score"] - r["ci"] > .5 for r in report["results"]):
        shutil.copyfile(winner, "assets/neural/standard.palnet")
        log_result("final", report["results"], f"Qualified {winner}.")
        print("Qualified", winner)
    else:
        log_result("final", report["results"], f"Rejected {winner}.")
        print("Failed final test")


if __name__ == "__main__":
    main()
