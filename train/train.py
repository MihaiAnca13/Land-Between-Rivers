#!/usr/bin/env python3
"""Trainer for the T&E network agent.

Reads replay shards written by `cargo run --release -- gen`, trains one network
and writes it back in the binary format `nn.rs` reads.

The network here must match `nn::Net` exactly. Anything that changes the shape
of a tensor is written into the weight file header, and `Net::load` refuses a
file whose header disagrees — so a mismatch fails loudly instead of quietly
producing an agent that plays random moves.

Losses
------
policy   cross-entropy of the MCTS visit distribution against a masked softmax
         over just the legal moves of each position
value    MSE on a TD(λ) target. The terminal score is mixed with the search's
         own backed-up value at each later ply: with no intermediate rewards the
         target is exactly `y_t = (1-λ)·v_search[t+1] + λ·y_{t+1}`, `y_last = z`.
         λ=1 is pure Monte Carlo (the old behaviour, high variance, one signal
         per game); λ<1 lets the value propagate backwards immediately. Plus BCE
         on win/lose on the Monte-Carlo outcome, and regression on the mover's
         own final score.

The policy loss is masked over the *recorded* legal moves, not the full factorised
head, so the network never spends capacity pushing down logits for actions that
were never on offer.
"""

import argparse
import glob
import os
import time

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

# Must match features.rs / nn.rs.
NFEAT = 243
NACT = 40
TRUNK = 128
VALUE_HIDDEN = 64
WIN_HIDDEN = 32
NPOS = 16 * 11 + 1
NCOL = 5
NKIND = 11
NMAG = 8
POLICY_KIND = NKIND
POLICY_POSCOL = NPOS * NCOL
POLICY_KINDCOL = NKIND * NCOL
POLICY_MAG = NMAG
POLICY_SCORE = 5
POLICY_OUT = POLICY_KIND + POLICY_POSCOL + POLICY_KINDCOL + POLICY_MAG + POLICY_SCORE
REC_FLOATS = NFEAT + 5 * NACT + NACT + 4 + 4 + 4 + 1 + 1 + 1 + 1 + 1

# Record field offsets, mirroring replay.rs::off.
O_SLOT = NFEAT
O_POLICY = O_SLOT + 5 * NACT
O_VALUE = O_POLICY + NACT
O_WIN = O_VALUE + 4
O_SEARCH_VALUE = O_WIN + 4
O_OWN = O_SEARCH_VALUE + 4
O_TOPLAY = O_OWN + 1
O_NACT = O_TOPLAY + 1
O_GAMELEN = O_NACT + 1
O_GAMEIDX = O_GAMELEN + 1


class Net(nn.Module):
    def __init__(self):
        super().__init__()
        self.l1 = nn.Linear(NFEAT, TRUNK)
        self.l2 = nn.Linear(TRUNK, TRUNK)
        self.l3 = nn.Linear(TRUNK, TRUNK)
        self.head_policy = nn.Linear(TRUNK, POLICY_OUT)
        self.head_value1 = nn.Linear(TRUNK, VALUE_HIDDEN)
        self.head_value2 = nn.Linear(VALUE_HIDDEN, 4)
        self.head_win1 = nn.Linear(TRUNK, WIN_HIDDEN)
        self.head_win2 = nn.Linear(WIN_HIDDEN, 4)
        self.head_score = nn.Linear(TRUNK, 1)

    def trunk(self, x):
        return F.relu(self.l3(F.relu(self.l2(F.relu(self.l1(x))))))

    def forward(self, x):
        h = self.trunk(x)
        return (
            self.head_policy(h),
            torch.sigmoid(self.head_value2(F.relu(self.head_value1(h)))),
            torch.sigmoid(self.head_win2(F.relu(self.head_win1(h)))),
            torch.sigmoid(self.head_score(h)).squeeze(-1),
        )


def load_replay(paths):
    starts = []
    feats, slots, pol, mask, value, win, own, nact, gid, toplay, sval = [], [], [], [], [], [], [], [], [], [], []
    for path in paths:
        with open(path, "rb") as fh:
            header = fh.readline().decode().split()
            if header[0] != "TNERPLY" or header[1] != "1":
                raise SystemExit(f"{path}: not a replay file")
            got = tuple(int(x) for x in header[2:6])
            if got != (NFEAT, NACT, POLICY_OUT, TRUNK) or int(header[7]) != REC_FLOATS:
                raise SystemExit(
                    f"{path}: layout mismatch {got} / rec={header[7]}; "
                    f"trainer expects {(NFEAT, NACT, POLICY_OUT, TRUNK)} / {REC_FLOATS}"
                )
            data = np.fromfile(fh, dtype="<f4")
        if data.size % REC_FLOATS:
            raise SystemExit(
                f"{path}: {data.size} floats is not a whole number of "
                f"{REC_FLOATS}-float records; the replay is truncated"
            )
        n = data.size // REC_FLOATS
        data = data.reshape(n, REC_FLOATS)
        feats.append(data[:, :NFEAT])
        slots.append(data[:, O_SLOT:O_POLICY].reshape(n, NACT, 5).astype(np.int64))
        pol.append(data[:, O_POLICY:O_VALUE])
        value.append(data[:, O_VALUE:O_WIN])
        win.append(data[:, O_WIN:O_SEARCH_VALUE])
        sval.append(data[:, O_SEARCH_VALUE:O_OWN])
        own.append(data[:, O_OWN])
        nact.append(data[:, O_NACT].astype(np.int64))
        gid.append(data[:, O_GAMEIDX].astype(np.int64))
        toplay.append(data[:, O_TOPLAY].astype(np.int64))
        # A game's plies are contiguous within a file, but files concatenate, so
        # the boundary set has to include every file start.
        starts.append(sum(x.shape[0] for x in feats))
        print(f"  {path}: {n} records")
    d = {
        "feats": np.concatenate(feats),
        "slots": np.concatenate(slots),
        "pol": np.concatenate(pol),
        "value": np.concatenate(value),
        "win": np.concatenate(win),
        "own": np.concatenate(own),
        "nact": np.concatenate(nact),
        "gid": np.concatenate(gid),
        "to_play": np.concatenate(toplay),
        "search_value": np.concatenate(sval),
    }
    d["game_offsets"] = np.array(sorted(set(starts)), dtype=np.int64)
    n = d["feats"].shape[0]
    mask = (np.arange(NACT)[None, :] < d["nact"][:, None]).astype(np.float32)
    d["mask"] = mask
    # Policy rows sum to 1 over the kept moves already (the writer renormalises);
    # guard anyway so a truncated write cannot produce a target that sums to 0.
    s = (d["pol"] * mask).sum(1, keepdims=True)
    s[s <= 0] = 1.0
    d["pol"] = d["pol"] * mask / s
    return d


def save_weights(net, path):
    tensors = [
        net.l1.weight, net.l1.bias,
        net.l2.weight, net.l2.bias,
        net.l3.weight, net.l3.bias,
        net.head_policy.weight, net.head_policy.bias,
        net.head_value1.weight, net.head_value1.bias,
        net.head_value2.weight, net.head_value2.bias,
        net.head_win1.weight, net.head_win1.bias,
        net.head_win2.weight, net.head_win2.bias,
        net.head_score.weight, net.head_score.bias,
    ]
    header = (
        f"TNE1\nnfeat {NFEAT}\ntrunk {TRUNK}\nvalue_hidden {VALUE_HIDDEN}\n"
        f"policy_out {POLICY_OUT}\n\n"
    ).encode()
    with open(path, "wb") as fh:
        fh.write(header)
        # Row-major [out][in] with `bias` last, matching Dense::read_from.
        for t in tensors:
            fh.write(t.detach().cpu().float().contiguous().numpy().astype("<f4").tobytes())


def td_lambda_targets(v_search, outcome, gid, file_starts, lam):
    """The value target, as a backward recursion within each game.

    With γ = 1 and no intermediate reward, the λ-return reduces to

        y_last = z
        y_t    = (1-λ)·v_search[t+1] + λ·y_{t+1}

    where `v_search` is the search's own backed-up value at the *next* position
    and `z` is the terminal utility. λ=1 collapses to the terminal outcome for
    every ply (plain Monte Carlo); λ=0 uses only the next search value.

    Games are contiguous runs of equal game id, split additionally at every file
    boundary so concatenating `it0.bin it1.bin` cannot merge two games.
    """
    n = v_search.shape[0]
    out = np.empty_like(v_search)
    boundaries = set(int(x) for x in file_starts) | {0, n}
    change = np.nonzero(np.diff(gid) != 0)[0] + 1
    boundaries |= set(int(x) for x in change)
    edges = sorted(b for b in boundaries if 0 <= b <= n)
    for a, b in zip(edges[:-1], edges[1:]):
        if b <= a:
            continue
        y = outcome[b - 1].copy()
        out[b - 1] = y
        for t in range(b - 2, a - 1, -1):
            y = (1.0 - lam) * v_search[t + 1] + lam * y
            out[t] = y
    return out


def policy_loss(logits, slots, target, mask):
    """Cross-entropy over each position's legal moves only.

    `logits` is [B, POLICY_OUT]; a move's logit is the sum of the five factorised
    head entries recorded for it, so gather once per component and add.
    """
    comp = (
        logits.gather(1, slots[:, :, 0])
        + logits.gather(1, slots[:, :, 1])
        + logits.gather(1, slots[:, :, 2])
        + logits.gather(1, slots[:, :, 3])
        + logits.gather(1, slots[:, :, 4])
    )  # [B, NACT]
    comp = comp.masked_fill(mask < 0.5, -1e30)
    logp = F.log_softmax(comp, dim=1)
    return -(target * logp).sum(1).mean()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--replay", nargs="+", required=True, help="replay files or globs")
    ap.add_argument("--out", required=True)
    ap.add_argument("--init", default="", help="warm-start from this weight file")
    ap.add_argument("--epochs", type=int, default=12)
    ap.add_argument("--batch", type=int, default=4096)
    ap.add_argument("--lr", type=float, default=2e-3)
    ap.add_argument("--value-weight", type=float, default=1.0)
    ap.add_argument("--win-weight", type=float, default=0.5)
    ap.add_argument("--score-weight", type=float, default=0.25)
    ap.add_argument("--lam", type=float, default=0.9,
                    help="TD(lambda) mixing: 1.0 is pure Monte-Carlo outcome")
    ap.add_argument("--device", default="cuda" if torch.cuda.is_available() else "cpu")
    ap.add_argument("--holdout", type=float, default=0.02)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--val-every", type=int, default=1)
    args = ap.parse_args()

    torch.manual_seed(args.seed)
    paths = []
    for p in args.replay:
        paths.extend(sorted(glob.glob(p)) or [p])
    print(f"loading replay from {len(paths)} file(s)")
    d = load_replay(paths)
    n = d["feats"].shape[0]
    n_games = int(d["gid"].max()) + 1
    print(f"{n} records, {n_games} games")
    if n_games < 2 and n > 100:
        # Without a per-record game id the holdout has to split *within* games,
        # and consecutive plies of a game are nearly identical states — the
        # validation loss then measures memorisation and means nothing. This
        # exact failure happened once (the writer never filled the field), and
        # it silently produced a checkpoint trained on nothing.
        raise SystemExit(
            f"every record has game index 0: {n} records but 1 game. The replay "
            "writer is not storing GAME_INDEX; regenerate the data."
        )

    # Split by *game*, not by record: consecutive plies of a game are almost
    # identical, so a record-level split leaks the validation set into training
    # and makes the validation loss meaningless.
    games = np.unique(d["gid"])
    if len(games) < 2:
        raise SystemExit(f"only {len(games)} distinct games in the replay; cannot split")
    rng = np.random.default_rng(args.seed)
    rng.shuffle(games)
    n_val_games = max(1, int(len(games) * args.holdout))
    val_games = set(games[:n_val_games].tolist())
    is_val = np.array([g in val_games for g in d["gid"]])
    tr = ~is_val
    print(f"train {tr.sum()} records / {len(games) - n_val_games} games, "
          f"val {is_val.sum()} records / {n_val_games} games")

    # Value target: TD(λ) over the search value, ending at the true outcome.
    value_target = td_lambda_targets(
        d["search_value"], d["value"], d["gid"], d["game_offsets"], float(args.lam)
    )
    print(
        f"value target TD(lam={args.lam}): mean {value_target.mean():.3f} "
        f"std {value_target.std():.3f}  (MC outcome std {d['value'].std():.3f})"
    )

    dev = torch.device(args.device)
    T = lambda x, dt=torch.float32: torch.as_tensor(x, dtype=dt).to(dev)
    tensors = {k: T(d[k]) for k in ["feats", "pol", "mask", "win", "own"]}
    tensors["value"] = T(value_target)
    tensors["slots"] = T(d["slots"], torch.long)

    net = Net().to(dev)
    if args.init:
        blob = open(args.init, "rb").read()
        end = blob.index(b"\n\n") + 2
        arr = np.frombuffer(blob[end:], dtype="<f4")
        header = blob[:end].decode().split()
        got_policy = int(header[header.index("policy_out") + 1])
        if got_policy == POLICY_OUT - POLICY_SCORE:
            # A checkpoint from before the immediate-score term has a shorter
            # policy head. Copy its rows and insert zeros for the new ones, so
            # the old behaviour carries over unchanged and only the new rows
            # have to be learned.
            trunk_n = TRUNK * NFEAT + TRUNK + 2 * (TRUNK * TRUNK + TRUNK)
            pw = got_policy * TRUNK
            pb = got_policy
            arr = np.concatenate([
                arr[:trunk_n],
                arr[trunk_n:trunk_n + pw],
                np.zeros(POLICY_SCORE * TRUNK, dtype="<f4"),
                arr[trunk_n + pw:trunk_n + pw + pb],
                np.zeros(POLICY_SCORE, dtype="<f4"),
                arr[trunk_n + pw + pb:],
            ])
            print(f"{args.init}: policy head grown by {POLICY_SCORE} score rows")
        expect = sum(t.numel() for t in [
            net.l1.weight, net.l1.bias, net.l2.weight, net.l2.bias,
            net.l3.weight, net.l3.bias, net.head_policy.weight, net.head_policy.bias,
            net.head_value1.weight, net.head_value1.bias,
            net.head_value2.weight, net.head_value2.bias,
            net.head_win1.weight, net.head_win1.bias,
            net.head_win2.weight, net.head_win2.bias,
            net.head_score.weight, net.head_score.bias])
        if arr.size != expect:
            raise SystemExit(f"{args.init}: has {arr.size} floats, model needs {expect}")
        off = 0
        with torch.no_grad():
            for t in [net.l1.weight, net.l1.bias, net.l2.weight, net.l2.bias,
                      net.l3.weight, net.l3.bias, net.head_policy.weight,
                      net.head_policy.bias, net.head_value1.weight,
                      net.head_value1.bias, net.head_value2.weight,
                      net.head_value2.bias, net.head_win1.weight,
                      net.head_win1.bias, net.head_win2.weight,
                      net.head_win2.bias, net.head_score.weight,
                      net.head_score.bias]:
                t.copy_(torch.as_tensor(arr[off:off + t.numel()].reshape(t.shape)).to(dev))
                off += t.numel()
        print(f"warm-started from {args.init}")

    opt = torch.optim.AdamW(net.parameters(), lr=args.lr, weight_decay=1e-4)
    tr_idx = np.nonzero(tr)[0]
    val_idx = np.nonzero(is_val)[0]
    # `run` iterates in ceil(len/batch) chunks, so floor here would leave the
    # scheduler one step short per epoch and it would raise at the end.
    steps_per_epoch = max(1, -(-len(tr_idx) // args.batch))
    sched = torch.optim.lr_scheduler.OneCycleLR(
        opt, max_lr=args.lr, total_steps=args.epochs * steps_per_epoch,
        pct_start=0.25, div_factor=10.0, final_div_factor=20.0)
    print(f"device={dev} params={sum(p.numel() for p in net.parameters())/1e3:.0f}k "
          f"steps/epoch={steps_per_epoch}")

    def run(idx, train):
        tot = np.zeros(5)
        seen = 0
        order = rng.permutation(idx) if train else idx
        for start in range(0, len(order), args.batch):
            b = order[start:start + args.batch]
            if len(b) < 8:
                continue
            bt = torch.as_tensor(b, device=dev)
            logits, v, w, sc = net(tensors["feats"][bt])
            lp = policy_loss(logits, tensors["slots"][bt], tensors["pol"][bt],
                             tensors["mask"][bt])
            lv = F.mse_loss(v, tensors["value"][bt])
            lw = F.binary_cross_entropy(w, tensors["win"][bt])
            ls = F.mse_loss(sc, tensors["own"][bt])
            loss = lp + args.value_weight * lv + args.win_weight * lw + args.score_weight * ls
            if train:
                opt.zero_grad(set_to_none=True)
                loss.backward()
                torch.nn.utils.clip_grad_norm_(net.parameters(), 5.0)
                opt.step()
                sched.step()
            tot += np.array([float(loss.detach()), float(lp.detach()), float(lv.detach()),
                              float(lw.detach()), float(ls.detach())]) * len(b)
            seen += len(b)
        return tot / max(seen, 1)

    best = float("inf")
    for epoch in range(args.epochs):
        t0 = time.time()
        tr_stats = run(tr_idx, True)
        va = run(val_idx, False)
        flag = ""
        if epoch % args.val_every == 0 or epoch == args.epochs - 1:
            if va[1] < best:
                best = va[1]
                save_weights(net, args.out)
                flag = "  <- saved"
        print(
            f"epoch {epoch + 1:>2}/{args.epochs}  "
            f"train loss={tr_stats[0]:.4f} pol={tr_stats[1]:.4f} val={va[1]:.4f} "
            f"v={va[2]:.4f} w={va[3]:.4f} s={va[4]:.4f}  "
            f"({time.time() - t0:.1f}s){flag}",
            flush=True,
        )
    if not os.path.exists(args.out):
        save_weights(net, args.out)
        print(f"wrote {args.out} (no validation improvement; saved final anyway)")
    else:
        print(f"wrote {args.out} (best val policy loss {best:.4f})")


if __name__ == "__main__":
    main()