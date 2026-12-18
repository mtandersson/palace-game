"""M2: behaviour cloning. Teach PalaceNet to copy an expert (Medium).

Every epoch plays fresh expert-vs-expert games in Rust (new seeds, so
there is no fixed dataset to overfit), trains on all of their decisions, and
logs to TensorBoard under rl/runs/<name>:

    nix develop .#rl-rocm -c python rl/train_bc.py --name bc-medium
    nix develop .#rl -c tensorboard --logdir rl/runs

Policy loss: cross-entropy where every menu entry with the same features as
the expert's move counts as correct (suit-equivalent duplicates).
Value loss: MSE between the value head and the final result.
"""
import argparse
import json
import time
from pathlib import Path

import numpy as np
import torch
from torch.utils.tensorboard import SummaryWriter

from palace_rl import collect_expert
from palace_rl.evaluate import evaluate
from palace_rl.model import PalaceNet, Segments, masked_log_softmax, pick_device, save
from palace_rl.viz import first_layer_figure, reference_figure

VAL_SEED = 1 << 36


def to_torch(data, device):
    b = data.batch
    return {
        "obs": torch.from_numpy(b.obs).to(device),
        "actions": torch.from_numpy(b.actions).to(device),
        "offsets": b.offsets,
        "labels": torch.from_numpy(data.labels).to(device),
        "outcome": torch.from_numpy(data.outcome).to(device),
    }


def gather(d, idx: np.ndarray, device):
    """Minibatch of decisions ``idx`` with their (CSR) action rows."""
    starts, ends = d["offsets"][idx], d["offsets"][idx + 1]
    counts = ends - starts
    rows = np.repeat(starts - np.concatenate([[0], np.cumsum(counts)[:-1]]), counts) + np.arange(counts.sum())
    offsets = np.concatenate([[0], np.cumsum(counts)])
    t = torch.as_tensor(idx, device=device)
    return (d["obs"][t], d["actions"][torch.as_tensor(rows, device=device)], offsets,
            d["labels"][t], d["outcome"][t])


def losses(model, obs, actions, offsets, labels, outcome, device):
    seg = Segments.from_offsets(offsets, device)
    logits, value = model(obs, actions, seg)
    logp = masked_log_softmax(logits, seg)                      # (n, w)
    acts = seg.pad(torch.arange(len(actions), device=device), -1).long()
    label_rows = acts[torch.arange(seg.n, device=device), labels]
    # Every entry whose features equal the expert's move is a correct answer.
    same = (actions[acts.clamp(min=0)] == actions[label_rows][:, None, :]).all(-1) & (acts >= 0)
    policy = -torch.logsumexp(logp.masked_fill(~same, float("-inf")), dim=-1).mean()
    acc = same[torch.arange(seg.n, device=device), logp.argmax(-1)].float().mean()
    value_loss = torch.mean((value - outcome) ** 2)
    return policy, value_loss, acc


@torch.no_grad()
def reference_cases(model, val, device, picks):
    cases = []
    for i in picks:
        obs, actions, offsets, labels, _ = gather(val, np.array([i]), device)
        seg = Segments.from_offsets(offsets, device)
        logits, value = model(obs, actions, seg)
        probs = torch.softmax(logits, 0).cpu().numpy()
        cases.append((obs[0].cpu().numpy(), actions.cpu().numpy(), probs, float(value[0]), int(labels[0])))
    return cases


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--name", default=time.strftime("bc-%Y%m%d-%H%M%S"))
    ap.add_argument("--expert", default="medium")
    ap.add_argument("--epochs", type=int, default=30)
    ap.add_argument("--games", type=int, default=4000, help="fresh expert games per epoch")
    ap.add_argument("--explore", type=float, default=0.1)
    ap.add_argument("--batch", type=int, default=2048)
    ap.add_argument("--hidden", type=int, default=256)
    ap.add_argument("--layers", type=int, default=2)
    ap.add_argument("--lr", type=float, default=1e-3)
    ap.add_argument("--value-weight", type=float, default=0.5)
    ap.add_argument("--eval-games", type=int, default=2000)
    ap.add_argument("--eval-every", type=int, default=5)
    ap.add_argument("--device", default="auto")
    ap.add_argument("--seed", type=int, default=0)
    args = ap.parse_args()

    torch.manual_seed(args.seed)
    device = pick_device(args.device)
    run = Path(__file__).parent / "runs" / args.name
    run.mkdir(parents=True, exist_ok=True)
    (run / "args.json").write_text(json.dumps(vars(args), indent=2))
    writer = SummaryWriter(run)
    metrics = open(run / "metrics.jsonl", "a")
    print(f"run {run}  device {device}"
          + (f" ({torch.cuda.get_device_name(device)})" if device.type == "cuda" else ""))

    model = PalaceNet(args.hidden, args.layers).to(device)
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, args.epochs)
    print(f"parameters: {sum(p.numel() for p in model.parameters()):,}")

    val = to_torch(collect_expert(args.expert, 500, seed=VAL_SEED, explore=args.explore), device)
    n_val = len(val["labels"])
    ref_picks = np.random.default_rng(0).choice(n_val, 6, replace=False)
    rng = np.random.default_rng(args.seed)

    for epoch in range(1, args.epochs + 1):
        t0 = time.perf_counter()
        data = collect_expert(args.expert, args.games, seed=args.seed * 10_000_000 + epoch * args.games,
                              explore=args.explore)
        t_data = time.perf_counter() - t0
        train = to_torch(data, device)
        n = len(train["labels"])
        model.train()
        sums = np.zeros(3)
        steps = 0
        perm = rng.permutation(n)
        for start in range(0, n, args.batch):
            idx = perm[start:start + args.batch]
            pol, val_loss, acc = losses(model, *gather(train, idx, device), device)
            loss = pol + args.value_weight * val_loss
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
            sums += [pol.item(), val_loss.item(), acc.item()]
            steps += 1
        sched.step()
        t_train = time.perf_counter() - t0 - t_data

        model.eval()
        with torch.no_grad():
            vs = np.zeros(3)
            vsteps = 0
            for start in range(0, n_val, 8192):
                idx = np.arange(start, min(start + 8192, n_val))
                vs += [x.item() for x in losses(model, *gather(val, idx, device), device)]
                vsteps += 1
        tr, va = sums / steps, vs / vsteps
        row = {"epoch": epoch, "decisions": n, "train_policy": tr[0], "train_value": tr[1], "train_acc": tr[2],
               "val_policy": va[0], "val_value": va[1], "val_acc": va[2],
               "sec_data": t_data, "sec_train": t_train, "lr": sched.get_last_lr()[0]}
        for k in ("policy", "value", "acc"):
            writer.add_scalars(f"bc/{k}", {"train": row[f"train_{k}"], "val": row[f"val_{k}"]}, epoch)
        writer.add_scalar("time/data_sec", t_data, epoch)
        writer.add_scalar("time/train_sec", t_train, epoch)
        writer.add_scalar("lr", row["lr"], epoch)
        for name, p in model.named_parameters():
            writer.add_histogram(f"weights/{name}", p, epoch)
            if p.grad is not None:
                writer.add_histogram(f"grads/{name}", p.grad, epoch)
        writer.add_figure("network/first_layer", first_layer_figure(model.state[0].weight.detach().cpu().numpy()), epoch)
        writer.add_figure("network/reference_positions", reference_cases_fig(model, val, device, ref_picks), epoch)

        line = (f"epoch {epoch:3d}  {n:7d} decisions  data {t_data:4.1f}s train {t_train:5.1f}s  "
                f"policy {tr[0]:.3f}/{va[0]:.3f}  value {tr[1]:.3f}/{va[1]:.3f}  "
                f"agree {tr[2]:.1%}/{va[2]:.1%}")
        if epoch % args.eval_every == 0 or epoch == args.epochs:
            for opp in ("easy", "medium"):
                r = evaluate(model, opp, args.eval_games, device)
                row[f"score_{opp}"], row[f"ci_{opp}"] = r.score, r.ci95
                writer.add_scalar(f"eval/score_vs_{opp}", r.score, epoch)
                writer.add_scalar(f"eval/draws_vs_{opp}", r.draws / r.games, epoch)
                line += f"\n           {r}"
        save(run / f"epoch{epoch:03d}.pt", model, epoch=epoch)
        print(line, flush=True)
        metrics.write(json.dumps(row) + "\n")
        metrics.flush()

    save(run / "final.pt", model, epoch=args.epochs)
    writer.close()


def reference_cases_fig(model, val, device, picks):
    return reference_figure(reference_cases(model, val, device, picks))


if __name__ == "__main__":
    main()
