"""Where does a cloned network disagree with its expert, and could it even agree?

1. Aliasing: group expert decisions whose network inputs are identical (same
   observation features and the same menu). If the expert's chosen move
   differs inside a group, the inputs lack information the expert uses; no
   network can reach 100% on those decisions.
2. Disagreements broken down by phase, stock, and the kind of move each side
   chose.

    nix develop .#rl -c python rl/analyze_bc.py rl/runs/<name>/final.pt
"""
import argparse
from collections import Counter, defaultdict

import numpy as np
import torch

from palace_rl import collect_expert
from palace_rl.model import Segments, load, masked_log_softmax
from palace_rl.viz import KINDS, describe_action, describe_state

SEED = 1 << 37


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("checkpoint")
    ap.add_argument("--expert", default="medium")
    ap.add_argument("--games", type=int, default=3000)
    ap.add_argument("--examples", type=int, default=12)
    args = ap.parse_args()

    d = collect_expert(args.expert, args.games, seed=SEED, explore=0.0)
    b = d.batch
    n = len(d.labels)
    model = load(args.checkpoint)
    model.eval()
    preds = np.empty(n, dtype=np.int64)
    with torch.no_grad():
        for s in range(0, n, 16384):
            e = min(s + 16384, n)
            off = b.offsets[s:e + 1] - b.offsets[s]
            seg = Segments.from_offsets(off, "cpu")
            logits, _ = model(torch.from_numpy(b.obs[s:e]),
                              torch.from_numpy(b.actions[b.offsets[s]:b.offsets[e]]), seg)
            preds[s:e] = masked_log_softmax(logits, seg).argmax(-1).numpy()

    def row(i, k):
        return b.actions[b.offsets[i] + k]

    agree = np.array([np.array_equal(row(i, preds[i]), row(i, d.labels[i])) for i in range(n)])
    print(f"{n} decisions from {d.games} {args.expert} games: network agrees {agree.mean():.2%}")

    # 1. Aliasing.
    groups = defaultdict(list)
    for i in range(n):
        menu = b.actions[b.offsets[i]:b.offsets[i + 1]]
        key = b.obs[i].tobytes() + np.unique(menu, axis=0).tobytes()
        groups[key].append(row(i, d.labels[i]).tobytes())
    aliased = conflicted = 0
    best_possible = 0
    for choices in groups.values():
        if len(choices) > 1:
            aliased += len(choices)
            c = Counter(choices)
            if len(c) > 1:
                conflicted += len(choices)
            best_possible += c.most_common(1)[0][1]
        else:
            best_possible += 1
    print(f"\nrepeated identical inputs: {aliased} decisions ({aliased / n:.1%}), of which "
          f"{conflicted} ({conflicted / n:.2%} of all) where the expert chose differently")
    print(f"ceiling for any network on these inputs: {best_possible / n:.2%}")

    # 2. Breakdown.
    zone = np.argmax(b.obs[:, 116:119], 1)
    stock_empty = b.obs[:, 106] == 0
    menu_size = np.diff(b.offsets)

    def report(name, keys):
        print(f"\nby {name}:")
        for k in sorted(set(keys)):
            m = keys == k
            print(f"  {str(k):<28} {m.sum():>8} decisions  agree {agree[m].mean():6.2%}  "
                  f"share of errors {(~agree & m).sum() / max((~agree).sum(), 1):6.1%}")

    report("zone", np.array(["hand", "face-up", "blind"])[zone])
    report("stock", np.where(stock_empty, "stock empty", "stock left"))
    bucket = np.select([menu_size == 1, menu_size <= 3, menu_size <= 8, menu_size <= 20],
                       ["1", "2-3", "4-8", "9-20"], "21+")
    report("menu size", bucket)
    exp_kind = np.array([KINDS[int(np.argmax(row(i, d.labels[i])[:6]))] for i in range(n)])
    net_kind = np.array([KINDS[int(np.argmax(row(i, preds[i])[:6]))] for i in range(n)])
    pairs = Counter(zip(exp_kind[~agree], net_kind[~agree]))
    print("\nerrors by (expert move kind -> network move kind):")
    for (e, k), c in pairs.most_common(10):
        print(f"  {e:>8} -> {k:<8} {c:>6}  ({c / max((~agree).sum(), 1):.1%} of errors)")

    print("\nexamples:")
    for i in np.flatnonzero(~agree)[: args.examples]:
        print(f"  {describe_state(b.obs[i])}  stock {round(b.obs[i, 106] * 52)}  "
              f"expert: {describe_action(row(i, d.labels[i]))}  net: {describe_action(row(i, preds[i]))}")


if __name__ == "__main__":
    main()
