"""M3: reinforcement learning with PPO, starting from a behaviour-cloned net.

Each update collects games from four groups of environments at once:
  - self-play: the current network plays both seats (both seats learn)
  - vs past selves: the other seat is a frozen snapshot from the pool
  - vs Medium and vs Easy: the built-in bots play the other seat in Rust
Only the current network's own decisions are trained. The reward is the
game result alone: +1 win, -1 loss, 0 draw.

Game playing runs in a background thread (Rust games on all CPU cores,
move choice on the GPU) while the GPU trains on the previous rollout, so
data is one update stale; PPO's ratio uses the probabilities of the network
that actually played. The critic reads concealed cards (training only; the
policy never does) and is warmed up first while the policy stays frozen.

    nix develop .#rl-rocm -c python rl/train_ppo.py \\
        --init rl/runs/bc-medium-512x3/final.pt --name ppo-2
    nix develop .#rl -c python rl/live.py          # watch it at :6007

Checkpoints and metrics use the same layout as behaviour cloning, so
TensorBoard, live.py and timelapse.py work on PPO runs. Whenever an
evaluation beats the best score vs Medium recorded in rl/runs/best.json,
the checkpoint is copied to rl/runs/best.pt.
"""
import argparse
import copy
import json
import random
import shutil
import time
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
import torch

from palace_rl import VecEnv, collect_expert
from palace_rl.evaluate import evaluate, evaluate_models
from palace_rl.model import Critic, Segments, act, load, masked_log_softmax, pick_device, save, select
from palace_rl.viz import first_layer_figure, reference_figure

RUNS = Path(__file__).parent / "runs"


class Collector:
    """Owns the environments and plays one rollout at a time."""

    def __init__(self, args, model, device):
        self.device = device
        self.play = copy.deepcopy(model).eval()
        self.opponent = copy.deepcopy(model).eval()
        self.stream = torch.cuda.Stream() if device.type == "cuda" else None
        base = args.seed << 44
        # Each group is split between 3 and 4 cards per row by --four-frac.
        # Records: (name, kind, env, vs_past mask); "4" marks the 4-per-row half.
        self.groups = []
        for size, frac, tag, off in ((3, 1 - args.four_frac, "", 0), (4, args.four_frac, "4", 3)):
            n_self, n_past = round(args.self_envs * frac), round(args.past_envs * frac)
            vs_past = np.zeros(n_self + n_past, bool)
            vs_past[n_self:] = True
            for kind, n, k in (("self", n_self + n_past, 0), ("medium", round(args.medium_envs * frac), 1),
                               ("easy", round(args.easy_envs * frac), 2)):
                if n:
                    env = VecEnv(n, kind, seed=base + ((off + k) << 40), cards_per_row=size, rules=args.rules,
                                 tablebase=args.standard_table)
                    self.groups.append((kind + tag, kind, env, vs_past if kind == "self" else None))
        if args.table_cutoff:
            for _, _, env, _ in self.groups:
                env.set_table_cutoff(True)
        self.first_id, total = {}, 0
        for name, _, env, _ in self.groups:
            self.first_id[name] = total
            total += env.n
        self.episode = np.zeros(total, np.int64)
        self.steps = args.steps

    def sync(self, model_state, opponent_state):
        """Only call while no rollout is running."""
        self.play.load_state_dict(model_state)
        self.opponent.load_state_dict(opponent_state)
        if self.stream is not None:
            torch.cuda.current_stream().synchronize()

    def rollout(self):
        if self.stream is None:
            return self._rollout()
        with torch.cuda.stream(self.stream):
            out = self._rollout()
        self.stream.synchronize()
        return out

    def _rollout(self):
        cols = defaultdict(list)
        results = {}  # (env, episode) -> (final value for seat 0, stalled at ply limit)
        stats = defaultdict(lambda: [0.0, 0, 0])  # score sum, games, draws per group
        for t in range(self.steps):
            for name, kind, env, vs_past in self.groups:
                b = env.observe()
                ids = self.first_id[name] + np.arange(env.n)
                if kind == "self":
                    learner = ~(vs_past & (b.seats != b.homes))
                else:
                    learner = np.ones(env.n, bool)
                pick = np.zeros(env.n, np.int64)
                li = np.flatnonzero(learner)
                o, a, off, _ = select(b.obs, b.actions, b.offsets, li)
                choice, logp, _ = act(self.play, o, a, off, self.device)
                pick[li] = choice
                for k, v in (("obs", o), ("priv", b.privileged[li]), ("actions", a), ("counts", np.diff(off)),
                             ("choice", choice), ("logp", logp), ("env", ids[li]),
                             ("episode", self.episode[ids[li]]), ("seat", b.seats[li]),
                             ("step", np.full(len(li), t))):
                    cols[k].append(v)
                oi = np.flatnonzero(~learner)
                if len(oi):
                    o2, a2, off2, _ = select(b.obs, b.actions, b.offsets, oi)
                    pick[oi] = act(self.opponent, o2, a2, off2, self.device)[0]
                # Table actions affect the outcome, but were not sampled by
                # the policy. Exclude them from PPO after computing returns.
                forced = np.zeros(env.n, bool)
                if b.table_choice is not None:
                    forced = b.table_choice >= 0
                    pick[forced] = b.table_choice[forced]
                cols["forced"].append(forced[li])
                homes = b.homes
                res = env.step(pick)
                for j in np.flatnonzero(res.done):
                    gid = ids[j]
                    if res.cut[j]:
                        v0 = float(res.cut_value[j]) * (1 if res.cut_seat[j] == 0 else -1)
                    else:
                        w = res.winner[j]
                        v0 = 0.0 if w < 0 else (1.0 if w == 0 else -1.0)
                    # A game cut at the ply limit (stalling) is kept apart
                    # from a real result, so training can punish both seats.
                    stalled = bool(res.truncated[j]) and not res.cut[j]
                    results[(gid, self.episode[gid])] = (v0, stalled)
                    self.episode[gid] += 1
                    if kind == "self" and not vs_past[j]:
                        continue  # self vs self is always 50%: not informative
                    group = name.replace("self", "past")
                    me = homes[j] if kind == "self" else res.seat[j]
                    mine = v0 if me == 0 else -v0
                    stats[group][0] += (mine + 1) / 2
                    stats[group][1] += 1
                    stats[group][2] += int(not res.cut[j] and res.winner[j] < 0)
        d = {k: np.concatenate(v) for k, v in cols.items()}
        d["offsets"] = np.concatenate([[0], np.cumsum(d["counts"])])
        return d, results, dict(stats)


def advantages(d, value, results, lam: float, stall_penalty: float = 0.0):
    """GAE(λ) with γ = 1 along each (env, episode, seat) sequence. Unfinished
    sequences bootstrap from their last value, which is then dropped. A game
    cut at the ply limit ends at -stall_penalty for both seats instead of a
    draw, so looping is never a safe way out of a lost position."""
    n = len(d["env"])
    adv = np.zeros(n, np.float32)
    ret = np.zeros(n, np.float32)
    keep = np.zeros(n, bool)
    order = np.lexsort((d["step"], d["seat"], d["episode"], d["env"]))
    key = np.stack([d["env"][order], d["episode"][order], d["seat"][order]], 1)
    breaks = np.flatnonzero((key[1:] != key[:-1]).any(1)) + 1
    for seq in np.split(order, breaks):
        env, ep, seat = d["env"][seq[0]], d["episode"][seq[0]], d["seat"][seq[0]]
        v = value[seq]
        r = results.get((env, ep))
        if r is None:
            if len(seq) < 2:
                continue
            seq, nxt, v = seq[:-1], v[1:], v[:-1]
        else:
            v0, stalled = r
            end = -stall_penalty if stalled else (v0 if seat == 0 else -v0)
            nxt = np.append(v[1:], end)
        delta = nxt - v
        a = np.zeros(len(seq), np.float32)
        run = 0.0
        for i in range(len(seq) - 1, -1, -1):
            run = delta[i] + lam * run
            a[i] = run
        adv[seq], ret[seq], keep[seq] = a, a + v, True
    return adv, ret, keep


class GpuRollout:
    """A rollout resident on the device, with distinct action rows."""

    def __init__(self, d, device):
        self.obs = torch.from_numpy(d["obs"]).to(device)
        self.priv = torch.from_numpy(d["priv"]).to(device)
        self.offsets = torch.from_numpy(d["offsets"]).to(device)
        self.choice = torch.from_numpy(d["choice"]).to(device)
        self.logp = torch.from_numpy(d["logp"]).to(device)
        acts = torch.from_numpy(d["actions"]).to(device)
        self.table, self.index = torch.unique(acts, dim=0, return_inverse=True)

    def minibatch(self, idx: torch.Tensor):
        starts = self.offsets[idx]
        counts = self.offsets[idx + 1] - starts
        new_off = torch.cat([counts.new_zeros(1), torch.cumsum(counts, 0)])
        rows = torch.repeat_interleave(starts - new_off[:-1], counts) + torch.arange(int(new_off[-1]),
                                                                                        device=idx.device)
        return self.obs[idx], self.priv[idx], Segments.from_torch(new_off), self.index[rows]

    @torch.no_grad()
    def values(self, critic, chunk=65536):
        return torch.cat([critic(self.obs[s:s + chunk], self.priv[s:s + chunk])
                          for s in range(0, len(self.obs), chunk)]).cpu().numpy()


def record_best(path: Path, score: float, ci: float, games: int, run: str, update: int, suffix: str = ""):
    """Keep the checkpoint with the best score against Medium in
    rl/runs/best-medium{suffix}.pt (suffix "-table": with the endgame table).
    rl/runs/best.pt is the ladder champion, written by gate.py."""
    meta = RUNS / f"best-medium{suffix}.json"
    best = json.loads(meta.read_text()) if meta.exists() else {"score_medium": -1}
    # A score from fewer games is noisier: it may not replace a better-measured one.
    if score <= best["score_medium"] or games < best.get("games", 0):
        return False
    shutil.copyfile(path, RUNS / f"best-medium{suffix}.pt")
    meta.write_text(json.dumps({"checkpoint": str(path), "run": run, "update": update, "score_medium": score,
                                "ci95": ci, "games": games, "time": time.strftime("%Y-%m-%d %H:%M:%S")},
                               indent=2))
    return True


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--init", required=True, help="checkpoint to start from")
    ap.add_argument("--critic-init", help="critic weights to start from (skips most warm-up)")
    ap.add_argument("--name", default=time.strftime("ppo-%Y%m%d-%H%M%S"))
    ap.add_argument("--updates", type=int, default=400)
    ap.add_argument("--steps", type=int, default=128, help="env steps per rollout")
    ap.add_argument("--self-envs", type=int, default=1024)
    ap.add_argument("--past-envs", type=int, default=512)
    ap.add_argument("--medium-envs", type=int, default=384)
    ap.add_argument("--easy-envs", type=int, default=128)
    ap.add_argument("--lr", type=float, default=1e-4)
    ap.add_argument("--critic-lr", type=float, default=3e-4)
    ap.add_argument("--critic-warmup", type=int, default=15, help="updates with the policy frozen")
    ap.add_argument("--epochs", type=int, default=3)
    ap.add_argument("--minibatch", type=int, default=8192)
    ap.add_argument("--clip", type=float, default=0.2)
    ap.add_argument("--entropy", type=float, default=0.005)
    ap.add_argument("--lam", type=float, default=0.95)
    ap.add_argument("--stall-penalty", type=float, default=1.0,
                    help="terminal value for BOTH seats when a game hits the ply limit, negated")
    ap.add_argument("--target-kl", type=float, default=0.03)
    ap.add_argument("--snapshot-every", type=int, default=20)
    ap.add_argument("--pool", type=int, default=12)
    ap.add_argument("--pool-from", nargs="*", default=[],
                    help="checkpoints (e.g. ladder champions) kept in the past pool for the whole run")
    ap.add_argument("--eval-every", type=int, default=10)
    ap.add_argument("--eval-games", type=int, default=2000)
    ap.add_argument("--checkpoint-every", type=int, default=5)
    ap.add_argument("--table-cutoff", action="store_true",
                    help="end training games where the endgame table takes over, with its value as result")
    ap.add_argument("--eval-tablebase", action="store_true",
                    help="evaluate with the endgame table playing covered positions")
    ap.add_argument("--device", default="auto")
    ap.add_argument("--torch-threads", type=int, default=4)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--four-frac", type=float, default=0.0,
                    help="share of every environment group dealt 4 cards per row (rest: 3)")
    ap.add_argument("--rules", choices=["house","standard"], default="house")
    ap.add_argument("--standard-table", action="store_true", help="play covered Standard moves from the local table")
    args = ap.parse_args()
    if args.standard_table and args.rules != "standard":
        ap.error("--standard-table requires --rules standard")
    standard = args.rules == "standard"
    if standard:
        if args.four_frac or args.table_cutoff or args.eval_tablebase:
            ap.error("Standard uses three cards and no House table")
        args.medium_envs = 0

    torch.manual_seed(args.seed)
    torch.set_num_threads(args.torch_threads)
    rng = np.random.default_rng(args.seed)
    device = pick_device(args.device)
    run = (RUNS / "standard" if standard else RUNS) / args.name
    run.mkdir(parents=True, exist_ok=True)
    (run / "args.json").write_text(json.dumps(vars(args), indent=2))
    from torch.utils.tensorboard import SummaryWriter
    writer = SummaryWriter(run)
    metrics = open(run / "metrics.jsonl", "a")
    print(f"run {run}  device {device}", flush=True)

    model = load(args.init, device)
    initial = copy.deepcopy(model).eval()
    critic = Critic().to(device)
    if args.critic_init:
        critic.load_state_dict(torch.load(args.critic_init, map_location=device, weights_only=True))
    opt = torch.optim.Adam(model.parameters(), lr=args.lr, eps=1e-5)
    copt = torch.optim.Adam(critic.parameters(), lr=args.critic_lr)
    pool = [copy.deepcopy(model.state_dict())]
    fixed = [load(p, device).state_dict() for p in args.pool_from]
    # The Rust environments must live and die on the worker thread.
    worker = ThreadPoolExecutor(max_workers=1)
    collector = worker.submit(Collector, args, model, device).result()

    if not standard:
        ref = collect_expert("medium", 60, seed=1 << 37)
        ref_picks = np.random.default_rng(0).choice(len(ref.labels), 6, replace=False)
        log_snapshot(writer, model, ref, ref_picks, device, 0)
    save(run / "epoch000.pt", model, epoch=0)

    collector.sync(model.state_dict(), pool[0])
    pending = worker.submit(collector.rollout)
    for update in range(1, args.updates + 1):
        t0 = time.perf_counter()
        d, results, stats = pending.result()
        t_wait = time.perf_counter() - t0
        # Next rollout plays with the weights trained so far, while we train.
        if update % args.snapshot_every == 0:
            pool.append(copy.deepcopy(model.state_dict()))
            pool = pool[-args.pool:]
        collector.sync(model.state_dict(), random.Random(update).choice(pool + fixed))
        if update < args.updates:
            pending = worker.submit(collector.rollout)

        g = GpuRollout(d, device)
        value = g.values(critic)
        adv, ret, keep = advantages(d, value, results, args.lam, args.stall_penalty)
        keep &= ~d["forced"]
        idx_all = np.flatnonzero(keep)
        ret_all = torch.from_numpy(ret).to(device)
        adv_all = torch.from_numpy(adv).to(device)
        train_policy = update > args.critic_warmup
        info = defaultdict(list)
        stop = False
        model.train()
        for _ in range(args.epochs):
            perm = torch.from_numpy(rng.permutation(idx_all)).to(device)
            for s in range(0, len(perm), args.minibatch):
                mb = perm[s:s + args.minibatch]
                obs, priv, seg, aidx = g.minibatch(mb)
                ret_t = ret_all[mb]
                closs = torch.mean((critic(obs, priv) - ret_t) ** 2)
                copt.zero_grad()
                closs.backward()
                torch.nn.utils.clip_grad_norm_(critic.parameters(), 1.0)
                copt.step()
                info["critic_loss"].append(closs.item())
                if not train_policy:
                    continue
                logits, own_value = model(obs, g.table, seg, aidx)
                logp_all = masked_log_softmax(logits, seg)
                logp = logp_all.gather(1, g.choice[mb][:, None]).squeeze(1)
                old = g.logp[mb]
                ratio = torch.exp(logp - old)
                adv_t = adv_all[mb]
                adv_t = (adv_t - adv_t.mean()) / (adv_t.std() + 1e-8)
                ploss = -torch.min(ratio * adv_t, ratio.clamp(1 - args.clip, 1 + args.clip) * adv_t).mean()
                probs = logp_all.exp()
                entropy = -(probs * logp_all.masked_fill(probs == 0, 0)).sum(-1).mean()
                vloss = torch.mean((own_value - ret_t) ** 2)  # public-only value head (aux)
                loss = ploss - args.entropy * entropy + 0.25 * vloss
                opt.zero_grad()
                loss.backward()
                torch.nn.utils.clip_grad_norm_(model.parameters(), 0.5)
                opt.step()
                with torch.no_grad():
                    kl = (old - logp).mean().item()
                info["policy_loss"].append(ploss.item())
                info["entropy"].append(entropy.item())
                info["kl"].append(kl)
                info["clipfrac"].append(((ratio - 1).abs() > args.clip).float().mean().item())
                info["own_value_loss"].append(vloss.item())
                if kl > args.target_kl:
                    stop = True
                    break
            if stop:
                break
        t_total = time.perf_counter() - t0

        var = np.var(ret[keep])
        explained = 1 - np.var(ret[keep] - value[keep]) / var if var > 0 else 0.0
        row = {"epoch": update, "table_moves": int(d["forced"].sum()), "decisions": int(keep.sum()), "sec_wait": t_wait, "sec_update": t_total,
               "explained_variance": float(explained), "policy_trained": train_policy,
               "distinct_actions": int(len(g.table))}
        for k, vals in info.items():
            row[k] = float(np.mean(vals))
        for grp, (score, n, dr) in stats.items():
            if n:
                row[f"train_score_{grp}"] = score / n
                row[f"train_draws_{grp}"] = dr / n
                writer.add_scalar(f"train/score_vs_{grp}", row[f"train_score_{grp}"], update)
        for k in ("critic_loss", "policy_loss", "entropy", "kl", "clipfrac", "own_value_loss"):
            if k in row:
                writer.add_scalar(f"ppo/{k}", row[k], update)
        writer.add_scalar("ppo/explained_variance", explained, update)
        writer.add_scalar("time/update_sec", t_total, update)
        writer.add_scalar("time/wait_for_games_sec", t_wait, update)

        line = (f"update {update:4d}  {row['decisions']:7d} dec  {t_total:4.1f}s (waited {t_wait:4.1f}s)  "
                f"critic {row.get('critic_loss', 0):.3f} ev {explained:.2f}")
        if train_policy:
            line += f"  kl {row['kl']:.4f} ent {row['entropy']:.3f} clip {row['clipfrac']:.2f}"
        line += "  train: " + " ".join(f"{k} {row[f'train_score_{k}']:.1%}" for k in ("medium", "easy", "past", "medium4", "easy4", "past4")
                                       if f"train_score_{k}" in row)

        checkpoint = run / f"epoch{update:03d}.pt"
        if update % args.checkpoint_every == 0 or update % args.eval_every == 0 or update == args.updates:
            save(checkpoint, model, epoch=update)
            torch.save(critic.state_dict(), run / "critic.pt")
        if not standard and (update % args.eval_every == 0 or update == args.updates):
            for opp in ("medium", "easy"):
                r = evaluate(model, opp, args.eval_games if opp == "medium" else args.eval_games // 2, device,
                             tablebase=args.eval_tablebase)
                row[f"score_{opp}"], row[f"ci_{opp}"], row[f"draws_{opp}"] = r.score, r.ci95, r.draws / r.games
                writer.add_scalar(f"eval/score_vs_{opp}", r.score, update)
                writer.add_scalar(f"eval/draws_vs_{opp}", r.draws / r.games, update)
                line += f"\n             {r}"
            if args.four_frac:
                r = evaluate(model, "medium", args.eval_games, device, tablebase=args.eval_tablebase, cards_per_row=4)
                row["score_medium4"] = r.score
                writer.add_scalar("eval/score_vs_medium_4row", r.score, update)
                line += f"\n             {r}  (4 per row)"
            r = evaluate_models(model, initial, args.eval_games, device, label="start")
            row["score_self"] = r.score
            writer.add_scalar("eval/score_vs_start", r.score, update)
            line += f"\n             {r}"
            if record_best(checkpoint, row["score_medium"], row["ci_medium"], args.eval_games, args.name, update,
                           "-table" if args.eval_tablebase else ""):
                line += "  -> new best-medium.pt"
            log_snapshot(writer, model, ref, ref_picks, device, update)
        print(line, flush=True)
        metrics.write(json.dumps(row) + "\n")
        metrics.flush()

    save(run / "final.pt", model, epoch=args.updates)
    worker.submit(collector.groups.clear).result()
    worker.shutdown()
    writer.close()


def log_snapshot(writer, model, ref, picks, device, step):
    """First-layer weights and the move probabilities on fixed positions
    (Medium's choice marked ★, to show the policy drifting from it)."""
    writer.add_figure("network/first_layer", first_layer_figure(model.state[0].weight.detach().cpu().numpy()), step)
    b = ref.batch
    cases = []
    for i in picks:
        o, a, off, _ = select(b.obs, b.actions, b.offsets, np.array([i]))
        with torch.no_grad():
            seg = Segments.from_offsets(off, device)
            logits, value = model(torch.from_numpy(o).to(device), torch.from_numpy(a).to(device), seg)
        cases.append((o[0], a, torch.softmax(logits, 0).cpu().numpy(), float(value[0]), int(ref.labels[i])))
    writer.add_figure("network/reference_positions", reference_figure(cases), step)
    for name, p in model.named_parameters():
        writer.add_histogram(f"weights/{name}", p, step)


if __name__ == "__main__":
    main()
